# 0144. Editions 0.3, 0.4 and 0.5 become stable at v0.7.2 (the stabilizing record of ADR 0121 rule 15)

- Status: Accepted by the Owner on 2026-12-10 (decision 79), on every recommended answer (Questions, answered). Revised the same day for option (ii) of the ADR 0139 amendment of 2026-12-10, and for the 25 findings of the adversarial review of 2026-12-10; the revisions, changes C1 to C17, and the answers to questions 8 to 11 were confirmed by the Owner on 2026-12-10 (decision 82). The follow-ups of ADR 0145's revision below were confirmed by the Owner on 2026-12-10 (decision 83, item 2). Written by the architect role. Issue #2920 lands the record.
  - Decision 79, item 1: v0.7.2 is named on condition of gates G1 to G9, and a failed gate moves the date by rule, with a dated note by the Owner. Item 2: a residual that a record states and the report lists is not an open issue under G4, provided this record restates it. The two accepted cases are the timing residual at `internal` that #1708 would close, and the missing per-peer share.
  - Decision 79, item 3 (ADR 0139 amendment, option (ii)): `main` keeps counting at most two edition lines. Editions `0.3` and `0.4` become stable here and are then retired by their own plan, ADR 0145, which the Owner accepted by decision 80 on 2026-12-10. Edition `0.5` is the stable edition that `main` keeps. This record promises `0.3` and `0.4` no stable life beyond the release that plan names.
  - Decision 82: changes C1 to C17 are confirmed, all stricter. Question 8: a new kind, "conformance fix", with the same lane S evidence as a soundness fix (rule 19). Question 9: a change of the solver or the encoding lands in these editions as a security fix, or when every obligation keeps its status and `una ita lock` repairs the lock (rules 16 and 19). Questions 10 and 11: the `quiet` step and the entries of `out_of_model` are stated in Appendix C under G7, not as residuals under G4.
  - Follow-ups of ADR 0145's revision after its review of 2026-12-10, all stricter, confirmed by the Owner on 2026-12-10 (decision 83, item 2):
    - U7017 is accepted at the `edition` line of any package of `0.3` or `0.4` in a case, root or dependency, by both stages of G6, and only on stderr and in the `--json` `diagnostics` array (C15, rule 16; ADR 0145 rule 11, review M1);
    - at the retirement release, the items of G6's corpus that hold a package of a retired edition are excluded at both tags, and only their deletion passes (rule 19, Appendix A item 4; ADR 0145 Appendix A, review M5 and H1);
    - ADR 0145's card #2935 lands by 2027-01-08 (Implementation plan, step 1; review M7);
    - the retirement release follows ADR 0145 rule 2, including its floor (e) for fixes merged before the switch and its rule 2 (d) for a slip past the start of the 1.0 maturity gate (option 3 of ADR 0145's question A, decision 83) (rule 16, "How long they are served").
- Date: 2026-12-10 (proposed and accepted the same day, decision 79). The evidence of Appendix B is completed by two dated evidence notes: one by 2027-02-19 (increment R0.7.1), and one on the gated commit of the stabilizing release, signed by the Owner before the tag (rule 15a).
- Deciders: the Owner. Decision 76 asks for one stabilizing record for editions `0.3`, `0.4` and `0.5`. Decision 77 sets the slot: the last changing release is v0.6.5 (2027-01-29), the quiet releases are v0.6.6, v0.7.0 and v0.7.1, and the stabilizing release is v0.7.2 (2027-02-26). The public wording is "the end of February 2027 at the earliest".
- Resolves: issue #2920 (card N1 of the edition stabilization plan of 2026-12-09, decision 77).
- Related:
  - ADR 0121, rules 5, 6 and 11 to 17, with its amendments of 2026-11-06, 2026-11-30 and 2026-12-01 and its note of 2026-11-13;
  - ADR 0139, rules 2 to 4 and 6, with its amendments of 2026-11-10, 2026-11-20, 2026-11-30 and 2026-12-01. Its amendment of 2026-12-10 (accepted by decision 79, option (ii); issue #2887) names v0.7.2, keeps rule 4's count at two, and replaces `docs/release-gates.md` rule 5;
  - ADR 0145, the retirement plan for editions `0.3` and `0.4` (accepted by decision 80; its revision after review confirmed by decision 83): retirement at v0.9.0 (2027-04-16) at the earliest, the warning U7017 from v0.7.3, and the justification "retired (ADR 0145)" at its release only;
  - ADR 0140 (editions `0.1` and `0.2` leave `main`; its switch is card #2523);
  - ADR 0120, rules 44 to 50 and its section "Edition `0.4`", and the settlement of its accumulation order (issue #2911);
  - the moves of ADR 0111 and ADR 0141 and the retargets of the two Proposed amendments (issues #2896 and #2898);
  - the formal coverage statement of editions `0.3` to `0.5` (issue #2914) and the hunt coverage plan for editions `0.4` and `0.5` of 2026-12-09 ("the hunt plan").
- Target: editions `0.3`, `0.4` and `0.5`. They stop being previews at the release this record names. No rule of any edition changes with this record. Edition `0.6` stays a preview.
- Amends, on acceptance:
  - `spec/13 §5` (the `preview:` line), `§6` (the report's `edition` section, values only) and `§7` (the preview markers of `0.3`, `0.4` and `0.5`);
  - `docs/release-gates.md`: the `preview` gate in `scripts/release-gates.sh`, as the cross-release differential of G6 and as the stability gate of rule 19. Rule 5 of that file is replaced by the companion ADR 0139 amendment (its item 7), not by this record;
  - `docs/guide/configure/package/edition.md`;
  - `CHANGELOG.md` and `changelog.d/`: the headings and fragment fields of G9;
  - ADR 0121, by the dated amendment of Appendix A, appended to ADR 0121 as its amendment of 2026-12-10.

> **In plain words.**
> - **What changes for a programmer.** Editions `0.3`, `0.4` and `0.5` stop being previews. From v0.7.2, a package on any of them gives the same result in every later release that serves its edition. A release may change one only to fix a soundness, security or conformance error, or to move the solver when no obligation changes status, and only with a lane S review on record.
> - **How long.** Edition `0.5` is the stable edition that `main` keeps. Editions `0.3` and `0.4` are stable until **v0.9.0 (2027-04-16) at the earliest**, the release their retirement plan names (ADR 0145), and are then retired. From v0.7.3, every release warns about it. After the retirement release, no release fixes `0.3` or `0.4`, security fixes included. Their users move to `0.5`, with `una migrate --to 0.5`.
> - **When.** At v0.7.2 (2027-02-26) at the earliest, and only if nine checks hold. Each check is listed below with how it is confirmed.
> - **If a check fails.** The date moves to the first release at which every check holds. No check is waived to keep the date.
> - **Security first.** A security fix that changes one of these editions is never held for the date. It lands at once, and the four quiet weeks start again.

## Questions, answered by the Owner on 2026-12-10

Each question is recorded with its recommended answer and the Owner's decision. **Decision 79 (2026-12-10) accepted every recommended answer to questions 1 to 7.** Questions 8 to 11 were added after the review; decision 82 (2026-12-10) answered them, in the next section.

1. **Name v0.7.2 as the stabilizing release, conditional on gates G1 to G9?**
   - **Recommended: yes.** It is the only February slot (decision 77). Rule 13 below moves the date when a gate fails, so the name carries no promise the gates do not support.
2. **When a gate fails, does the date move by rule, with a dated note that names the new release, or does the record go back for a new acceptance?**
   - **Recommended: by rule (rule 13), with a dated note signed by the Owner.** The checks do not change, only the release. The tag is the Owner's in either case.
3. **The hunt saturation rule (G8): 14 clean nightly rounds and 2 clean sweeps before the quiet period starts, as the hunt plan proposes, or 30 rounds?**
   - **Recommended: 14 rounds and 2 sweeps to start the quiet period, and no High finding in any round of the quiet period.** The exploratory run continues every night through the quiet period, so at v0.7.2 the record holds at least 14 + 28 = 42 consecutive clean rounds. Requiring 30 rounds before the freeze would cost two more weeks and move the date to March.
   - *Revised after the review (M1).* The statistical reading: if the rounds were independent and identically distributed, zero High findings in n rounds would bound the per-round detection rate at 1 − 0.05^(1/n) with 95% confidence: 6.9% for n = 42, 19.3% for n = 14. **The rounds do not meet that assumption:** each runs on a different head of `main`, and the generators are fixed, so their blind spots repeat every round. The figure bounds how often these generators find a High finding, not how many High errors remain. A rate of 7% per round is still consistent with a High finding about every 14 nights. The sweeps carry the weight at the start.
4. **Is a residual that a record states and the report lists an "open soundness or security issue" under G4?**
   - Two cases matter: the timing residual at `internal` that #1708 would close (ADR 0117, `information.timing` lists it), and the per-peer share that ADR 0123's Proposed amendment of 2026-11-08 would add (an availability residual of the amendment of 2026-11-02, decision 5).
   - **Recommended: no, if it is stated in this record (rule 15) and listed by the report or the guide.** A residual found to be exploitable beyond its statement becomes a card and a security fix, in every edition, and restarts the clock. If the Owner answers yes, the closing part of each lands in every edition before the freeze, and the retargets change with it.
   - Decision 79, item 2 accepted exactly these two cases. Any other residual needs its own Owner decision; decision 82 (questions 10 and 11) settled that the `quiet` step and the entries of `out_of_model` are not residuals.
5. **Is tool configuration outside the frozen surface?** This covers `quality.toml`, `quality.una`, `guarantees.*` (ADR 0131, ADR 0127, ADR 0128) and `spec/32`.
   - **Recommended: yes (rule 16).** These files configure tools that serve every edition, as messages and tools do. `ita.una` and `ita.lock` are package files of edition `0.4` and are frozen.
6. **After stabilization, does the `preview` gate keep running on `0.3`, `0.4` and `0.5` as a gate for stable editions?** In that mode, its only accepted justification is "soundness or security fix".
   - **Recommended: yes (rule 19).** Rule 16 of ADR 0121 promises this. Cost: O(c) for c cases per release, as today.
   - *Revised after the review (H3, H4).* The first text said that the gate "makes a silent break of the promise fail mechanically". A diff of expected outputs cannot do that: it does not see traces, obligation statuses other than errors, report values, or a newly accepted program. The claim holds only for the cross-release differential that G6 now defines, on its corpus, and the label "soundness or security fix" now needs lane S evidence that the gate checks (rule 19). Decision 82 adds two kinds to that mode, "conformance fix" and "solver", with the same evidence (questions 8 and 9).
7. **Stabilize the three editions together only, with no fallback to `0.3` and `0.4` first?** The hunt plan's option (c) is to stabilize `0.3` and `0.4` first.
   - **Recommended: together only (decision 76).** A split needs a new record. Rule 14 of ADR 0121 allows `0.3` alone or `0.3` with `0.4`, so a split stays possible later if `0.5` slips by months.

## Changes after acceptance (2026-12-10), confirmed by the Owner on 2026-12-10 (decision 82)

The adversarial review of 2026-12-10 found 7 High, 10 Medium and 8 Low findings. Most said that a gate passed on a label or a heading, not on the property it names. Each change below keeps the accepted design: v0.7.2 named on condition, gates G1 to G9, 14 rounds plus 2 sweeps, the three editions together only, tool configuration outside the frozen surface, and only the two stated residuals of decision 79 outside G4. The resolution of every finding is in the review file.

**Stricter gates** (each makes a gate check the property it claims). **C1 to C17: confirmed by the Owner 2026-12-10 (decision 82).**

| # | Change | Why, in one line | Finding |
|---|---|---|---|
| C1 | G6 becomes a cross-release differential: the previous weekly tag's `una` and the candidate's run on one corpus, and their outputs are compared byte for byte, minus a committed list of volatile fields. | A diff of expected outputs sees no trace, no obligation status, no report value and no newly accepted program. | H3 |
| C2 | A G9 entry is any change to what these editions accept or reject or to a result, under any heading, with the new kind "looser"; edition `0.3` gets a changelog heading; every changelog fragment declares `editions:` and `kind:` in fields a test checks. | Edition `0.3` had no heading, and loosenings were filed under "Other changes". | H2 |
| C3 | In stable mode, a justification is valid only with a lane S card and an adversarial review with `verdict: pass` on the merged head; the gate checks that both exist. | A label alone can be written by anyone, as #2645 showed. | H4 |
| C4 | G4 drops "with a reproducer", adds a query for unlabeled cards that name these editions or their `spec/` sections, and records the query, its output and a hash. | ADR 0121 rule 15 asks for no reproducer, and a missing label must not pass the gate. | H5 |
| C5 | Every item of the frozen surface, including the Itá format, the lock format and the report and Core keys, is subject to the soundness and security exception, with a migration that `una ita` or `una fix` applies. | Without it, a broken digest algorithm in `ita.lock` could not be fixed in `0.4` and `0.5`. | H7 |
| C6 | The solver version, `encoding_version` and `step_budget` that a lock pins are part of the frozen surface. A wall-clock `unknown` in the differential is re-run once and, if it persists, makes the gate INCOMPLETE: never a pass, never a silent change. | A solver upgrade changes what locked packages accept (U5003) and can turn `proven` into `unknown`. | H6 |
| C7 | **The quiet period, defined.** It starts at the later of the gated commit of the release that landed the last change and the moment saturation holds. It lasts at least 28 × 24 h, gated commit to gated commit, and at least one weekly stable release. Every restart of G8 restarts G9. Only weekly stable tags count as releases or as "the previous tag"; nightly-channel tags do not. | The start, the length and the meaning of "release" were ambiguous, and a High finding fixed outside the editions restarted G8 but not G9. | M2 |
| C8 | After a High finding, saturation (14 rounds and 2 sweeps) must hold again before the quiet period restarts. Only rounds whose head contains the last fix to these editions count. Each round has floors per edition and per family. | Rounds on code without the fix say nothing about it, and a round could be almost all one edition. | M1 |
| C9 | **Evidence completed at the gated commit.** Appendix B is filled by two dated evidence notes: one with the evidence up to v0.7.1, by 2027-02-19, and one for the rows of the gated commit, signed by the Owner before the tag. No tag without the second note. | An accepted record is immutable, so the evidence of a later commit cannot be "filled before acceptance". | M3 |
| C10 | Each hunt round writes a record (seed, head SHA, programs per edition and family, findings, SHA-256 of its log), committed under `una` `docs/validation/`. | The working copy of the counters was outside any repository and had no history. | M4 |
| C11 | G1 checks a committed table that classifies every Accepted record (binds these editions: landed, moved, every-edition, or tooling only); a script fails on an Accepted record missing from it. ADR 0130 is added as moved. | A grep of `Target:` lines misses stale targets, "every edition" records and cumulativity. | M5 |
| C12 | The code and primary position of each diagnostic of these editions are frozen; message text is not. | The gate already fails on a code change, and agents key their repairs on codes. | M6 |
| C13 | After stabilization, trust that the toolchain adds and that reaches packages of these editions (`tcb`, `out_of_model`) needs a record that says so, a lane S review and an entry under the stable heading; otherwise it is limited to the preview edition. | Runtime growth for `0.6` would otherwise change what stable proofs rest on, with no entry. | M7 |
| C14 | `preview` is a gate of `scripts/release-gates.sh` and its record. It moves to class F only when #2690 to #2695 land. | `docs/release-gates.md` rule 4 still says that `.github/workflows` is not a gate. | M10 |
| C15 | U7017, the warning of ADR 0145, is accepted by the differential only from the release ADR 0145 names for it, only as that one code at the `edition` line, and only when nothing else in the case changes. *Widened on 2026-12-10 by ADR 0145's revision (review M1): at the `edition` line of any package of `0.3` or `0.4` in the case, root or dependency, by both stages; see rule 16.* | ADR 0145 adds a warning to the stable editions from v0.7.3; the differential compares codes. | M6, with ADR 0145 rule 11 |
| C16 | **The flip lands alone.** The release PR of the stabilizing release merges without the flip. The flip is one commit that merges only after the night run on the commit before it is green with every gate holding. If any gate fails, the flip does not merge, and the release ships the editions as previews with no further commit. | The gated commit carried the flip, so a failed gate needed another commit and gate run, which process v6 skips. | L6 |
| C17 | Smaller tightenings: the pin case of G3 runs on arm64 and x86-64 (L4); G5 adds a conformance case per U7007 with the old form, its diagnostic and its repair (L5); the Learn chapter is `19-editions`, with a test in una-by-example that each ledger entry has an anchor (L3); the re-check log of G7 is attached with its hash (L7); a Medium finding after acceptance is fixed before the gated commit (L8). | Each check was a reading or a narrower run than the rule it confirms. | L3, L4, L5, L7, L8 |

**Questions added after the review, answered by the Owner on 2026-12-10 (decision 82).** Each would narrow a promise or count something under G4 that decision 79 did not name.

8. **A lawful path for ordinary bug fixes after the freeze (H4).** May a fix that makes the implementation conform to the specification change a stable edition? This covers a crash on a valid program, a valid program rejected against the spec, and a difference between the interpreter and native code. ADR 0121 rule 16 allowed only soundness and security fixes, so such bugs would either stay until the next edition or be mislabeled as soundness fixes.
   - Recommended: yes, as its own kind, "conformance fix".
   - **Decision 82: yes.** A conformance fix is its own kind. It needs the same lane S evidence as a soundness fix (C3, rule 19), its changelog entry cites the spec rule it restores, and in the quiet period it restarts G9 like any change. Rules 12 and 19 and Appendix A item 4 (c) state it.
9. **The solver after stabilization (H6).** May the solver, `encoding_version` or `step_budget` change for a reason other than a security fix while these editions are served? Any such change makes every locked package fail with U5003 until it is locked again, which is a change to what the editions accept.
   - (a) No: a change of the solver or the encoding lands only as a security fix. (b) Yes, under stated conditions. Recommended: (b).
   - **Decision 82: (b).** A change of the solver or the encoding lands in these editions as a security fix, or as an entry of kind "solver" when every obligation of the G6 corpus keeps its status under both solvers, the lock is the only other difference, and `una ita lock` repairs it, with the lane S evidence of rule 19; in the quiet period it restarts G9. Rules 16 and 19 and Appendix A item 5 (d) state it.
10. **The `quiet` step under G4 (M8).** The first text listed "the `quiet` step, argued and not proven" as a residual. It is a gap in the formal proof (the formal coverage statement, gap 1), not a stated residual of an accepted record.
    - **Decision 82, as recommended: it is not a G4 residual.** Appendix C states it as "argued, not proven" under G7. It becomes an open issue under G4 only if a card records a suspected defect.
11. **The entries of `out_of_model` under G4 (M8).** The first text listed them as residuals. They are declared trust assumptions (`spec/07 §1`), listed by every report.
    - **Decision 82, as recommended: they are not G4 residuals and not open issues.** Appendix C restates them under G7, and rule 18 with C13 bounds their growth.

## Context

Since the switch of ADR 0140 (#2523, planned for R0.5.7), `main` serves editions `0.3`, `0.4` and `0.5`, all previews. Under ADR 0140 rule 7, until a stabilizing record declares one stable, **no supported release serves a stable edition**. Decision 76 brings the stabilization of all three forward from R0.5.21 (about the end of March 2027) to the end of February 2027.

`una --version` (installed binary, v0.5.5, 2026-12-09) prints:

```
una 0.5.5
editions: 0.1, 0.2, 0.3, 0.4, 0.5
preview: 0.3, 0.4, 0.5
z3: 5.1.0
```

ADR 0121 rule 15 makes an edition stable only by a record of its own, which names the release and lists checks that the release gates confirm. Rule 14 makes `0.3` stable no later than `0.4`. The amendment of 2026-11-06 extends the rules to `0.5`. So one record can make all three stable at one release, and this is that record.

The gap analysis of the edition stabilization plan (§1) found these gaps on `origin/main` at `001dc8b4b`:
- two accepted records that target these editions have not landed (ADR 0111, ADR 0141);
- the ledger's guide pages and Learn sections are incomplete;
- one unsettled point remains (ADR 0120's L and KB);
- 10 P0 and 12 P1 soundness or security items are open;
- no generated clash check and no coverage check exist;
- no `preview` gate exists;
- the formal coverage is stated only in general terms (`docs/security/tcb.md`);
- the hunt gate runs nothing in `0.5`.

Every gap has a card or a draft card. The plan judges February possible but not likely. The hunt plan puts the chance of February below one in three, with late March 2027 as the realistic earliest date. This record therefore states the date as conditional and fixes, in advance, what moves it.

## Decision

### A. The release

1. **The stabilizing release.** Editions `0.3`, `0.4` and `0.5` become stable at release **v0.7.2**, the increment R0.7.2 of `main` (release PR on Friday 2027-02-26, tag by the Owner), if gates G1 to G9 of section B hold on its gated commit. Otherwise they become stable at the release that rule 13 names.
2. **Not a minor release.** v0.7.2 is an increment of the toolchain release R0.7. It creates no edition, and it makes existing editions stable. The ADR 0139 amendment of 2026-12-10 allows this; it was accepted with this record (decision 79).
3. **Together.** The three editions become stable at one release, as decision 76 asks and ADR 0121 rule 14 allows. A plan that makes only some of them stable needs a new record.

### B. The checks (ADR 0121 rule 15)

Each gate states what must hold, how it is confirmed, and its deadline.
- "The record" is Appendix B, the evidence table, completed by the evidence notes of rule 15a.
- "Release gates" are those of `docs/release-gates.md`, run by `scripts/release-gates.sh` on the gated commit of v0.7.2.
- "A release" is a weekly stable increment, gated with a PASS release record and tagged by the Owner. A nightly-channel tag (`v0.N.k-nightly.<date>`) is not a release here.
- "A change to these editions" is any change to what edition `0.3`, `0.4` or `0.5` accepts or rejects (including the code and primary position of a diagnostic), or to the result of a program it accepts: the status, output and trace of each run, the status of each obligation, and the values of the report and the Core export other than the declared volatile fields of G6.
- A gate that cannot be confirmed counts as failed. INCOMPLETE is not PASS.

4. **G1: every accepted record that binds these editions has landed, or a dated amendment moves it.**
   - **What holds.**
     - Landed in `0.3`: ADRs 0092, 0093, 0094, 0100, 0103, 0104, 0105, 0109 and 0114.
     - Landed in `0.4`: ADRs 0116, 0117, 0122 and 0123.
     - Landed in `0.5`: ADRs 0119, 0120, 0126 and 0137. The Target lines of 0119 and 0120 still say `0.4`; their amendments moved them to `0.5`.
     - Binding every edition, and so these: ADRs 0095, 0096, 0097, 0099, 0101, 0102 and 0132. ADR 0098 (editions `0.1` and `0.2`) binds `0.3` and later by cumulativity.
     - Moved by dated amendments: ADR 0111 (arenas) and ADR 0141 (elementary functions of `F64`) to edition `0.6`; ADR 0130 to edition `0.8` (its amendment of 2026-11-06).
     - ADR 0131 is read by rule 16: its tool configuration is outside the frozen surface, and its package files are those of ADR 0122.
     - The two Proposed amendments that would loosen `0.4` are retargeted to edition `0.6` (decision 77, item 2): ADR 0123 of 2026-11-08 and ADR 0117 of 2026-11-22 (second).
     - Every amendment already decided that changes these editions has merged: ADR 0093 (#2869), ADR 0116 (#2866), ADR 0038 (#2870), ADR 0103 loosening 2 (#2766), ADR 0123 IF6 (#2856), and the ADR 0140 switch (#2523, #2524, #2525).
   - **How it is confirmed.**
     - A committed table (card N1b of the stabilization plan, not yet filed; in `docs/plan/`) classifies **every** Accepted record under `docs/adr` on the gated commit, read with its latest amendment, as one of: binds these editions and landed (with its spec section, ledger entry, changelog entry or conformance cases); binds them and moved (with the amendment); binds every edition; or tooling only, or other editions only.
     - A committed script, run by release gate `docs`, enumerates every record whose status is Accepted and fails if one is missing from the table, or if the table's file is older than a record's latest amendment.
     - A reviewer who did not write the table checks each "landed" and "moved" row. The script's output and its SHA-256 go in the record.
   - **Deadline.** Amendments accepted by 2027-01-08. Every change they cause to these editions merges by the freeze, 2027-01-29 22:00. The table and the script by 2027-01-15.
5. **G2: the ledger is complete.**
   - **What holds.** Each of the 31 ledger entries (18 of `0.4`, 13 of `0.5`; `crates/una-project/src/ledger.rs`) has:
     - at least one conformance case;
     - its edition-test entries, of the kinds `New`, `Stricter` and `Looser`, each `Stricter` entry citing its ledger clash id;
     - a guide page with an `## Edition` part;
     - its `explain` texts;
     - a section with an anchor in the Learn chapter on editions, una-by-example `19-editions` (the older `14-editions` is not this chapter).
   - **Edition `0.3`.** It has no ledger, by ADR 0121 rule 13. For `0.3` the record cites `spec/13 §7`, the `0.3` conformance cases, and the records of G1. ADR 0140 rule 20 retires the `0.2`-to-`0.3` corpus of the edition test, so no edition-test pair covers `0.3` after the switch; the record says so.
   - **How it is confirmed.**
     - Release gate `tests`: `crates/una-project/tests/ledger.rs` and `crates/una-cli/tests/editions.rs` pass. They include the tests of issues #2902 (kinds and a `New` package per entry) and #2916 (each entry names its guide page, and the page has an `## Edition` part).
     - Release gate `docs`.
     - A test in una-by-example (una-by-example#156) reads the ledger's entry ids at the `una` commit it pins and fails if `19-editions` lacks an anchor for one. The record holds its output at the pinned commit, which must be the gated commit or a commit whose `ledger.rs` is identical to it.
   - **Deadline.** Tests by 2027-01-29. Pages and Learn sections by 2027-02-19: docs are not changes to the editions, so they may land in the quiet period.
6. **G3: the unsettled point is settled.**
   - **What holds.** The only unsettled point in the ledger, "the accumulation order of 0120's kernels (L, KB)" (`ACCUMULATION_ORDER`, `ledger.rs`), is settled by a dated amendment of ADR 0120. The settlement draft (issue #2911) recommends settling at the current values: L = 256 bytes divided by the element size, and KB = 64. That settlement changes no result, has no rule 6 entry and does not touch the quiet period. If the Owner settles on other values, the change is a rule 6 entry of kind "unsettled point" and must merge by 2027-01-22 (R0.6.4).
   - **How it is confirmed.**
     - The amendment is accepted.
     - On the gated commit, every ledger entry's `unsettled` list is empty.
     - The report of a package that uses `sum` lists no unsettled point.
     - The conformance case that pins L and KB (the settlement draft's §5.1 item 7) passes in both engines **on every shipped target** (arm64 and x86-64), since ADR 0120 dispatches kernels by processor: release gate `tests`, the differential native test, and the hosted x86-64 evidence.
   - **Deadline.** Amendment accepted by 2027-01-08 (R0.6.2).
7. **G4: no open soundness or security issue against a construct of these editions.**
   - **What holds.** No card is open for a soundness or security issue in edition `0.3`, `0.4` or `0.5`, or in a rule these editions share, **whether or not it has a reproducer**: an issue found by argument, by review or by the formal model counts. Every confirmed High or Critical finding of the hunt and the sweeps has a card, a merged fix, and its reproducer in the regression corpus (#2877). Today's list (plan §1.4, unverified) is:
     - P0: #2861 to #2867, #2870, #2875 (re-filed from #2804) and #2878;
     - P1: #2869, #2880 and #2890 to #2894 (re-filed from #2843 to #2848), #2889 (from #2816), #2912 (from #2831), the U4003 finding (#2895), #2903 and #2904 (from #2849 and #2850).
   - **Residuals (decision 79, item 2).** A residual is not an open issue when its accepted record states it, the report or the guide lists it, and Appendix B restates it. Exactly two residuals are accepted:
     - the timing residual at `internal` that #1708 would close (ADR 0117; `information.timing` lists it);
     - the missing per-peer share of servers (ADR 0123, amendment of 2026-11-02; the Proposed amendment of 2026-11-08 that would add it is retargeted to `0.6`).

     The `quiet` step and the entries of `out_of_model` are not residuals under this rule and not open issues (decision 82, questions 10 and 11): Appendix C states them under G7. The `quiet` step becomes an open issue only if a card records a suspected defect in it. Any other residual needs an Owner decision before the gated commit.
   - **How it is confirmed.**
     - On the gated day, two read-only board queries. (1) Open cards in lane S or labeled soundness or security. (2) Open cards, of any label, whose title or body names edition `0.3`, `0.4` or `0.5`, or a `spec/` section that these editions use. The reviewer classifies each card of (2) in Appendix B as "not soundness or security" or "an open issue". The record holds the exact queries, their output and its SHA-256. The gate holds when (1) is empty for these editions and (2) has no card classified as an open issue.
     - Each fix's merge commit is an ancestor of the gated commit.
     - Release gate `hunt` passes, with the regression corpus in it.
     - Advisories are the Owner's to publish and do not block this gate.
   - **Deadline.** Every fix merges by the freeze. A fix after the freeze restarts G9 (rule 14).
8. **G5: the generated clash checks and the coverage check exist and pass** (ADR 0121 rule 11, for the pairs `0.3` to `0.4` and `0.4` to `0.5`).
   - **What holds.** Tests derive these differences from the compiler's own tables:
     - the keyword tables, including `const`, `var` and `let` as U7007 in `0.5`;
     - the prelude and built-in methods by receiver type;
     - the variants of closed kinds.

     A word, name or variant missing from the ledger fails the test. Generated packages expect U0101, U1002 or U2007. The coverage check fails if any ledger entry lacks a `New` package or any clash lacks a `Stricter` entry or a generated case. **Each U7007 of ADR 0121 rule 5** (including `let` in `0.5` and the constructs moved under ADR 0139 rule 7) has a conformance case with the old form, its diagnostic and its repair, and a test fails if one is missing.
   - **How it is confirmed.** Release gate `tests` on the gated commit runs the tests of issues #2901 and #2902, and the record names each test. Every clash these checks find is fixed, or listed with its migration, before the freeze.
   - **Deadline.** Built by 2027-01-01 (R0.6.1), green from then on.
9. **G6: the `preview` gate exists as a cross-release differential, and found no change in the quiet period.**
   - **The gate.** A release gate `preview` (ADR 0121 rule 12, as Appendix A item 3 extends it) in `docs/release-gates.md` and `scripts/release-gates.sh`, recorded in the release record like every other gate.
     1. **Two binaries.** The previous release's `una` (its published archive for the gate machine's target, checked against the digest in its validation summary, or a build of its tag) and the candidate's.
     2. **One corpus,** the union of: the conformance cases of these editions at the candidate and at the previous tag; `examples/`; the `docs/std` packages; and the hunt's fixed slice with the regression corpus, for these editions.
     3. **What is compared,** byte for byte, after removing only the volatile fields named in a committed list (`scripts/preview-gate/volatile.txt`, or the path issue #2888 chooses):
        - `una check --json`: each diagnostic's code and primary position, and the status of each obligation;
        - `una run` and `una test`: status, output and `--trace`;
        - the report and the Core export.

        Message text is not compared (rule 16). The volatile list starts with fields that differ between two runs of one binary (times, paths, the tool's version). Adding a field to it after the gate's first run needs a lane S review, and the record holds the list's SHA-256 on the gated commit.
     4. **Expectations first.** The diff of expected outputs of ADR 0121 rule 12 stays as a cheap first stage. Both stages must pass.
     5. **Solver time.** Obligations run under their locked `step_budget`. An `unknown` that the wall-clock guard (`spec/12 §5` rule 4) causes in either binary is re-run once. If it persists, the gate is INCOMPLETE, never PASS, and never counted as "no change".
   - **What holds.** In the quiet period, for each release, the gate finds **zero differences** in these editions. A case renamed with byte-identical files passes. A new case passes only if both binaries give the same output on it: a program that the previous release rejected and the candidate accepts is a difference.
   - **At v0.7.2.** The release flips the preview values. The one extra justification of Appendix A item 2 covers that flip and nothing else.
   - **How it is confirmed.** The release record of each of v0.6.6, v0.7.0, v0.7.1 and v0.7.2 shows `preview` PASS, with zero differences in these editions (at v0.7.2, only the flip), the corpus size per edition, and the SHA-256 of the gate's log. The gate runs in `scripts/release-gates.sh` on the gate machine. It becomes a class F gate on hosted runners only when cards #2690 to #2695 land and `docs/release-gates.md` rule 4 changes; a hosted result does not count before then.
   - **Cost.** O(c) per release for c corpus programs, times two binaries, plus at most one build of the previous tag. Today c is about 2,250 conformance manifests over these editions, plus the examples, the `docs/std` packages and the hunt slice (not measured). Issue #2888 measures its time on the gate machine.
   - **Deadline.** Built by 2026-12-25 (R0.6.0, issue #2888). First run at v0.6.1 against v0.6.0, so it has four January releases to settle.
10. **G7: the coverage of the three editions by the formal model is stated.**
    - **What holds.** Appendix C holds the statement, in the form of §5.1 of the formal coverage statement (issue #2914). It lists what the re-check covers, what it covers in part, and what is not modeled, construct by construct. It states the `quiet` step as "argued, not proven", and restates the entries of `out_of_model`. It ends with the plain sentence: "no server, no collection, no concurrent construct, no floating or decimal number and no program with dependencies is proven by the formal model in these editions."
    - **Numbers.** The coverage numbers come from a committed script run on the gated commit, not from a hand count. The placeholders of the statement are filled from that run.
    - **Rows the statement checks.** Rows 0.4-8 (`Clock.now`) and 0.4-13 (`std.limit`) are confirmed by a run of the re-check, as the statement's open question 3 asks. The log of that run and its SHA-256 are attached to the record.
    - **How it is confirmed.**
      - Release gate `formal` passes (no `sorry`; three standard axioms; replay of past findings).
      - The coverage script's output and the re-check log are attached to the record, each with its SHA-256.
      - A reviewer who did not write the statement checks each row against the importer's refusals (`Import.lean`, `scripts/formal-restrictions.sh`).
    - **Deadline.** Statement by 2027-01-15 (R0.6.3, issue #2914). Numbers refreshed on the gated commit.
11. **G8: the security hunt has families that run in each edition, and the hunt reached saturation.**
    - **Families.** The hunt gate runs, in its fixed slice:
      - in edition `0.3`, families B and Q, the `0.3` sample of every operator, and #818 (units of measure, refined elements, U3025 and U3026);
      - in edition `0.4`, families D and Y, with families W (timing) and N (servers) moved into the gate (#2884);
      - in edition `0.5`, families Z and M (#2909 and #2910), and the new families E, X, V, A and L of the hunt plan, each of which generates `0.5`.

      `DEFAULT_EDITIONS` no longer names `0.1` or `0.2` (#2879; today it is `("0.1", "0.2")` in `scripts/security-hunt/hunt/families/__init__.py`).
    - **A round.** One nightly exploratory run (#2907) on a fresh seed, on the current head of `main`, of at least 7,000 programs, with these floors: at least 2,000 programs in each of editions `0.3`, `0.4` and `0.5`; and each family, in each edition it generates, at least as many programs as it has in the gate's fixed slice. A run below a floor is not a round. **Only a round whose head contains the merge of the last fix to these editions counts.**
    - **Saturation** (hunt plan §4.4). The quiet period may start only when all of these hold:
      1. every construct row of the hunt plan's §2 has a gate family in its edition, and the gate is green;
      2. the last 14 consecutive nightly rounds found no High finding;
      3. the last 2 adversarial sweeps, at least a week apart, found no High finding;
      4. every High finding ever confirmed in these editions has its fix merged and its reproducer in the corpus (#2877).

      A High finding is a confirmed finding of severity High or Critical, or a lane S P0. It resets the round and sweep counters. A Medium finding does not reset them, but it is fixed before the gated commit; a fix that changes these editions restarts G9 like any change. The record states the result as "the hunt reached saturation by the rule of the hunt plan §4.4", with the counters overall and per cluster. **This is a stopping rule, not a proof** (question 3).
    - **Through the quiet period.** The exploratory run continues every night. A High finding in the quiet period is fixed at once. It restarts G8: saturation, 14 rounds and 2 sweeps, must hold again, counted only on heads that contain its fix. Every restart of G8 restarts G9, whether or not the fix changes these editions.
    - **How it is confirmed.**
      - Release gates `hunt` and `hunt-linux-arm64` pass on the gated commit, with the families above in the fixed slice.
      - Each round and each sweep writes a record: seed, head SHA, programs per edition and per family, findings with severity and triage reference, and the SHA-256 of its log. The records are committed to `una` under `docs/validation/hunt/` (#2907) within a day of the round. The record of this ADR cites their hashes. A working copy outside the repository is not evidence.
    - **Deadline.** Families built by 2027-01-08. Saturation reached by 2027-01-29.
12. **G9: the quiet period.**
    - **What holds.** No change to these editions (section B, preamble) lands during the quiet period, under any heading.
      - **Start:** the later of (a) the gated commit of the release that landed the last change to these editions, and (b) the end of the round or sweep that completed saturation (G8).
      - **Length:** at least 28 × 24 h from the start to the gated commit of the stabilizing release, by the committer times of those commits on `main`; and at least one release between them.
      - **Restarts:** every change to these editions, and every restart of G8, restarts the period at its own release (or at the moment saturation holds again, if later).
    - **What counts as a change.** Every kind counts: U7007, unsettled point, soundness fix, security fix, conformance fix, solver (rule 19), stricter, **looser**, and a key or value of the report or the Core export. A change counts whatever heading its changelog entry has.
    - **The changelog.** `CHANGELOG.md` gains a heading for edition `0.3` like those of `0.4` and `0.5`. Every fragment in `changelog.d/` carries two fields, `editions:` (the editions it changes, or `none`) and `kind:` (one of the kinds above, or `none`). A test refuses a fragment without them, or with an edition but `kind: none`, and the release PR's assembly places each fragment under the heading its fields name.
    - **The planned slot.** The last changing release is v0.6.5 (2027-01-29). The quiet releases are v0.6.6, v0.7.0 and v0.7.1. The stabilizing release is v0.7.2 (2027-02-26), 28 days later: the minimum, with no slack. The slot holds only if v0.7.2's release PR merges no earlier in the day than v0.6.5's did, and if saturation holds by v0.6.5's gated commit.
    - **How it is confirmed.**
      - The fragments of v0.6.6 to v0.7.2 on the gated commit name none of these editions (the fragment test passes, and the record lists their fields).
      - G6 found zero differences for each of those releases.
      - The release record of each release exists and is PASS.
      - The record states the start, its reason (a) or (b), and the two committer times.

      A red night that skips a day's train does not restart the period. A change to these editions, or a restart of G8, does.

### C. If a check fails

13. **The date moves; nothing is waived.**
    - **No waiver.** No gate of section B is waived, made optional, marked passed on a partial run, or met by an exception. A gate that does not hold means v0.7.2 does not make the editions stable. It ships them as previews, and its changelog says so.
    - **The flip lands alone (C16).** The release PR of the stabilizing release merges without the flip. The flip (step 6 of the implementation plan) is one commit, merged only after the night run on the commit before it has every release gate PASS and every gate G1 to G9 holding. Its own night run then validates it, and it is the gated commit. If a gate fails before the flip merges, the flip does not merge, and the release ships the editions as previews with no further commit. If the night run of the flip commit is red, process v6 applies: the train skips, the flip is reverted first, and the date moves by this rule.
    - **The new release.** The stabilizing release becomes the first later increment at whose gated commit every gate holds. When a change landed in release X, that is the first increment at least 28 × 24 h and at least one release after X's gated commit, and after saturation holds again if G8 restarted. With weekly increments, that is X plus four at the earliest. For example, a fix in v0.6.6 (2027-02-05) moves the release to v0.7.3 (2027-03-05) at the earliest.
    - **How it is named.** A dated note appended to this record, signed by the Owner, names the new release. The checks do not change, so the record is not accepted again (question 2). ADR 0145's retirement release moves by the same number of weeks (ADR 0145 rule 2), by its own dated note.
    - **Public text.** The site and the changelog say "at the earliest" until the tag (decision 77, item 1).
14. **Security over schedule.** A fix of a soundness or security error that changes what one of these editions accepts, or the result of a program it accepts, lands as soon as it is ready, in the quiet period too. Its release has the changelog entry of G9, and G9 restarts from that release (decision 76). The fix is never held, batched or deferred to keep the date. A conformance fix or a solver change (rule 19) may also land in the quiet period, and restarts G9 the same way.
15a. **The evidence notes (C9).** This record is immutable once landed, so its evidence is added by dated notes appended to it, never by editing Appendix B:
    - **Note 1,** by 2027-02-19 (R0.7.1): every row of Appendix B with its evidence up to the gated commit of v0.7.1, with commit SHAs and SHA-256 of logs. Rows that need the gated commit say so.
    - **Note 2,** on the gated commit of the stabilizing release: the rows of that commit (G1 script, G4 queries, G6, G7 numbers, G8 gates, G9). The Owner signs it before the tag. **No tag is made without it.**

### D. What is frozen (ADR 0121 rule 16)

15. **What is stated in the record.**
    - Appendix B restates the two residuals of G4.
    - Appendix C holds the formal coverage statement of G7.
    - Appendix B gives the settled meaning of G3.

    These are part of what the stable editions promise, read with the records.
16. **The frozen surface.** From the stabilizing release, editions `0.3`, `0.4` and `0.5` have the promise of a stable edition. A later release from `main` that serves one of them MUST NOT change what they accept or reject, nor the result of a program they accept (status, output, trace, the status of each obligation, and the values of the report and the Core export), except under rule 19. This covers, for each edition:
    - **Syntax and words:** its syntax, its keywords and reserved words, and its contextual keywords with their positions;
    - **Rules:** its rules of typing, labels, authority, ownership, contracts and obligations;
    - **Diagnostics:** the code and the primary position of each diagnostic. The message text is not frozen;
    - **Headers:** the headers of its prelude, its built-in methods and its standard modules. A standard module gains a name in these editions only with a rule 6 entry, so library additions go to edition `0.6` or later (decision 77, item 2);
    - **Package files:** its `una.toml` tables (edition `0.3`), and `ita.una` and `ita.lock` (editions `0.4` and `0.5`). Changes of the Itá format go to edition `0.6` or later (decision 77, item 2), except under rule 19;
    - **The solver:** the solver version, `encoding_version` and `step_budget` that `verification.lock` or `ita.lock` pins (`spec/12 §9` rule 1, `spec/13 §7`; a mismatch is U5003). A change of any of them is a change to these editions. It lands only as a security fix, or as a "solver" entry under the conditions of rule 19 (decision 82, question 9);
    - **Settled meanings:** the meaning of its constructs, including the accumulation order settled by G3 and the numeric chains of ADR 0120;
    - **Keys:** the keys of the report and of the Core export that these editions added.

    **The exception covers every item (C5).** A fix of a soundness or security error MAY change any item of this list, including the format of `ita.lock` or `ita.una` (a broken digest or signature algorithm, a provenance field) and a key of the report or the Core export (one that leaks information). It needs the evidence of rule 19, its changelog entry, and a migration that `una ita` or `una fix` applies, named by the repair of the diagnostic that the old form now gets.

    **Not frozen.** These keep improving, as for every edition, and are not changes to the editions:
    - messages, `explain` texts, repairs and `una fix`;
    - speed, and the implementation under ADR 0120 rule 44, when every compared output of G6 stays the same;
    - the tools and their configuration: `quality.toml`, `quality.una`, `guarantees.*` and `spec/32` (ADR 0131, question 5);
    - the formal model's coverage, which may only grow;
    - the warning U7017 of ADR 0145, from the release that ADR 0145 names for it, only at the `edition` line of a package of edition `0.3` or `0.4` in the case, the root or a dependency, and only on stderr and in the `diagnostics` array of `--json` (C15, as ADR 0145's revision of 2026-12-10 widens it). Both stages of G6 accept it there. It never changes an exit code, a status, an output, a trace or an obligation, and it never appears in a run's standard output, the report (its `warnings` key included) or the Core export (ADR 0145 rule 11). G6 fails any other difference in the same case, and a U7017 anywhere else.

    U7007 stays for every form a preview release changed. The ledger becomes a record of history.

    **How long they are served.** Edition `0.5` stays on `main` as its stable edition (ADR 0139 rule 4, amendment of 2026-12-10, item 4). Editions `0.3` and `0.4` stay on `main`, with this promise unchanged, until the retirement release of ADR 0145 (v0.9.0, 2027-04-16, at the earliest, moved by its rule 2, which also holds it back until every fix merged before its switch has shipped in a release that serves them; if a slip passes the start of the 1.0 maturity gate, its rule 2 (d) places it after v1.0.0, at a release that a note signed by the Owner names before v1.0.0 is tagged (decision 83)), and they leave only by it.
 That release does not change them: it no longer serves them, refuses their packages with U7002 or U7008, and never checks them under other rules in silence. The promise then binds the releases that served them, which stay published and unchanged, as ADR 0140 rule 4 reads it for editions `0.1` and `0.2`. After that release, no release fixes `0.3` or `0.4`, security fixes included. This record does not retire any edition.
17. **What the release changes.** The stabilizing release changes only values, no key:
    - `una --version` no longer lists `0.3`, `0.4` or `0.5` after `preview:`. If edition `0.6` is open, the line reads `preview: 0.6`; otherwise the text has no `preview:` line and the JSON has `"preview": []`;
    - the report's `edition` section has `"preview": false` for a package of these editions, and `preview_constructs` is `[]` (`spec/13 §6` already says so for a stable edition);
    - `spec/13 §7` replaces "**Edition `0.N` is a preview**" with the stable wording for each of the three, citing this record;
    - `Edition::is_preview` (`crates/una-project/src/manifest.rs`) returns false for them.
18. **What does not change, and trust after stabilization.** Rule 17 of ADR 0121 binds as before. Noninterference, authority checking and memory safety are not weakened for any program. This record adds no trusted base and no `out_of_model` entry. The Gate 1 pin, the frozen tag of `release/v0.1`, does not move. Edition `0.6` stays a preview under ADR 0121. ADR 0139 rule 5 (the last edition closed before 1.0 becomes the stable edition of 1.0) is unchanged.
    - **Trust that later work adds (C13).** After stabilization, a change that grows `tcb` or `out_of_model` (ADR 0121 rule 2 (b): the runtime, `una-sys`) for packages of these editions needs all of: a record that states it as affecting these editions, a lane S review, and an entry under the stable editions' heading of kind "security fix" or "soundness fix" with the evidence of rule 19. Otherwise the growth is limited to packages of the preview edition. G6 shows it as a difference in the report values, so it cannot pass in silence.
19. **After stabilization.** The `preview` gate (G6, the differential) keeps running on each of these editions that `main` serves, as its stability gate, against the previous release.
    - **Justifications.** A difference in these editions passes only with a changelog entry under the stable editions' heading of one of these kinds (decision 82, questions 8 and 9):
      - "soundness fix";
      - "security fix";
      - "conformance fix": a fix that makes the implementation meet the specification (a crash on a valid program, a valid program rejected against the spec, a difference between the interpreter and native code). Its entry cites the spec rule it restores;
      - "solver": a change of the solver version, `encoding_version` or `step_budget` that a lock pins, when the G6 differential shows every obligation of its corpus with the same status under both solvers, and the only other difference is the lock, which `una ita lock` rewrites and the repair of U5003 names. Any other solver or encoding change lands only as a security fix.
    - **Evidence the gate checks (C3), for every kind above.** The entry names a lane S card and an adversarial review file under `docs/reviews/` whose `verdict: pass` names a commit that is an ancestor of the candidate and contains the fix. The gate checks mechanically that the card number is in the entry, that the review file exists, that its verdict is `pass`, and that its commit is the merged head of the fix. A label alone fails.
    - **Retirement.** At the retirement release of ADR 0145 only, the items of the corpus that hold a package of `0.3` or `0.4` (a root or a dependency, by its manifest or by fallback) are excluded at both tags, and their deletion passes with the justification "retired (ADR 0145)", by the ADR 0121 amendment that ADR 0145 appends (its Appendix A, item 2). Any other difference of an edition still served fails, as before.
    - The quiet period no longer applies: a later security fix needs no new record and no waiting.

## Costs

- **Time and space.** This record adds no algorithm to the compiler.
- **The `preview` gate (G6).** O(c) in time and space per release for c corpus programs, times two binaries, plus at most one build of the previous tag; the justification lookup is a hash map from case to entry. Today the conformance part is about 2,250 manifests over these editions (2,252 by a `git grep` of `edition` lines on `fdd79e1f6`: 778 of `0.3`, 581 of `0.4`, 893 of `0.5`), plus the examples, the `docs/std` packages and the hunt slice. Its wall time is not measured; card N5 measures it on the gate machine.
- **The clash checks.** They cost O(k) for k entries of the keyword, prelude, method and variant tables per edition pair, plus one check per generated package.
- **G1's script and the fragment test.** O(r) for r records, and O(f) for f fragments per release.
- **Serving three stable editions.** An edition switch in the checker is an O(1) table lookup. What grows is test cost: it is linear in the number of editions `main` serves, for the conformance suite, the edition-test pairs and the hunt families. Under the ADR 0139 amendment (option (ii)), that cost lasts only until ADR 0145's switch, after which `main` serves `0.5` stable and the current preview.
- **The hunt.** The fixed slice grows by #2884 (403 programs) and the new families. The round floors of G8 fit in the 7,000 programs of a round. The hunt plan estimates sizes and budgets; nothing is measured. Each new budget is pinned on its first gate run (`docs/release-gates.md`, "The hunt gate"). Re-saturation after a High finding in the quiet period costs at least 14 nights.

## Security

Stabilization does not change a guarantee. It changes how much a later release may change. Five risks are named:

- **A frozen error.** A soundness or security error found after v0.7.2 is still fixed: rule 16 keeps its exception for every item of the frozen surface, and rule 19 keeps the gate. The promise never holds back a fix.
- **A mislabeled change.** A change that is not a fix could pass under a fix's label. Rule 19 makes the gate check the lane S card and the adversarial review on the merged head, not the label.
- **Stable, but not proven.** The two headline features of `0.5`, collections and the numeric foundation, are outside the formal model, as are servers and tasks of `0.4`, and the `quiet` step is argued, not proven. Appendix C says so in plain words. A reader may take "stable" to mean more than it does. The guide's paragraph on formal coverage (formal coverage statement §5.2) ships before the tag.
- **A short stable life for `0.3` and `0.4`.** From ADR 0145's retirement release, no release fixes editions `0.3` and `0.4`, security fixes included (forward only). A user who stays on the last release that serves them keeps every later error. ADR 0145's warning (U7017 from v0.7.3), its diagnostic and `una migrate --to 0.5` exist to move users to `0.5` before then, and the release notes of v0.7.2 state the retirement release.
- **Pressure on the date.** A date creates pressure to classify a finding below High, or to hold a fix. Rule 14 forbids holding a fix. The severity of a finding is set by the hunt's triage before anyone checks the date, and the record lists each finding's severity with its triage reference.

## Consequences

- A user can choose a stable edition again from v0.7.2: edition `0.5`. Since the ADR 0140 switch, no supported release has offered one. Editions `0.3` and `0.4` are stable too, but only until v0.9.0 at the earliest; new packages should not choose them.
- New constructs, loosenings, Itá format changes and library additions go to edition `0.6` or later. Edition `0.6` grows: ADR 0142, ADR 0111, ADR 0141, the two retargeted amendments, and the precision cards #1708, #1789, #1790 and #1792.
- Every soundness or security fix to these editions after the tag still ships in the next release from `main`, with its changelog entry, its lane S evidence and its advisory, and is never backported.
- **Four editions on `main`, for a bounded interval.** From the release in which edition `0.6` opens (its first construct, R0.6.1 or R0.6.5) until ADR 0145's retirement release (v0.9.0 at the earliest), `main` serves four editions: `0.3`, `0.4` and `0.5` (previews until v0.7.2, stable after it) and `0.6`. ADR 0139 rule 4's last sentence allows this interval until the accepted plan lands, and ADR 0145 ends it. The count does not reach five: edition `0.8` does not open while `0.6` is a preview (ADR 0145 rule 7a, decision 83).
 After it, `main` serves `0.5` stable and the current preview: two editions, as rule 4 requires.
- Lane S review is the bottleneck from December to the freeze, and after stabilization every change to these editions needs it. Feature work in R0.6 yields to the cards of section B (decision 76).
- If a check fails, the date moves by whole weeks (rule 13), and ADR 0145 moves with it. The hunt plan judges March 2027 the realistic outcome.

## Alternatives considered

- **Stabilize at R0.5.21 (end of March 2027), as the roadmap had it.** The Owner chose earlier (decision 76).
- **Stabilize `0.3` and `0.4` first, and `0.5` later** (hunt plan option (c)). `0.4` has hunt families today, and `0.5` has none. This is not chosen, because decision 76 asks for the three together. It stays possible by a new record under ADR 0121 rule 14 (question 7).
- **Set the date by the saturation rule only, with no calendar target** (hunt plan option (b)). This is not chosen as the primary rule, because the Owner asked for a date. Rule 13 has the same effect when a check fails: the date is a floor, and the gates decide.
- **Accept the quiet period with security fixes inside it, and do not restart the clock.** This is rejected by decision 76. A fix that changes an edition is a change, and the quiet period exists to show that changes have stopped.
- **Leave the unsettled point open and stabilize anyway.** ADR 0121 rule 15 item 3 does not allow it.
- **Keep G6 as a diff of expected outputs.** Rejected after the review (H3): it cannot see traces, obligation statuses, report values or a newly accepted program.
- **Read G9 from changelog headings.** Rejected after the review (H2): edition `0.3` had no heading, and loosenings were filed elsewhere.

## Implementation plan

The cards are those of the stabilization plan §4 and the hunt plan §4.6, plus N1b and the extensions of #2888 and #2907 named here. In order:

1. **Governance, by 2027-01-08.**
   - The ADR 0139 amendment of 2026-12-10 (#2887, accepted with option (ii)) and the edition-`0.6` retargets of ADR 0111 and ADR 0141 (#2896), accepted with this record by decision 79.
   - The retirement plan for editions `0.3` and `0.4` (ADR 0145), accepted by decision 80; its amendments are appended by its card #2935 by 2027-01-08, with this group, so that the guide and the site state its release from January and v0.7.2's notes state it again (ADR 0145 revision, review M7).
   - The reading of ADR 0131 (#2897, rule 16 here).
   - The retargets of the two Proposed amendments (#2898).
   - The ADR 0120 settlement (#2911).
   - The Owner's answers to questions 8 to 11 of this record, given by decision 82 on 2026-12-10.
2. **Machinery, by 2027-01-01.**
   - The `preview` gate as the differential of G6, with its volatile list, its stable mode and the evidence check of rule 19 (#2888, R0.6.0).
   - The `editions:` and `kind:` fields of every changelog fragment, the test that refuses a fragment without them, the heading for edition `0.3`, and the assembly by field (G9; part of #2888).
   - The generated clash checks (#2901) and the edition-test kinds with the coverage check and the U7007 cases (#2902, R0.6.1).
   - Hunt gate off `0.1` and `0.2` (#2879, with #2523, R0.5.7).
   - W and N into the gate (#2884), the exploratory run with its floors, its counters and its committed round records under `docs/validation/hunt/` (#2907), and the regression corpus (#2877).
3. **Coverage and fixes, by 2027-01-29.**
   - The lane S fixes of G4.
   - The new hunt families (E, X, V, A, L, Z, M; #2909 and #2910).
   - #818, and sweeps #2885 and #2913 with their fixes.
   - Generated clash cases that the clash checks find.
   - The formal coverage script and statement (#2914), and the re-check run of rows 0.4-8 and 0.4-13 with its log.
   - The classification table of every Accepted record and its script (plan card N1b, by 2027-01-15).
4. **Docs, by 2027-02-19.** Guide pages (#2915, #2917, #2918 and #2916), the Learn chapter `19-editions` with its anchor test (una-by-example#156), and the site text (#2871 and website#272).
5. **The record**, accepted on 2026-12-10 (decision 79), landed by issue #2920. Evidence note 1 by 2027-02-19 (R0.7.1).
6. **The stabilizing release**, v0.7.2, in two steps (rule 13):
   - the release PR: version and changelog, with a heading "Editions `0.3`, `0.4` and `0.5` are stable" written conditionally until the flip merges, and one sentence that names v0.9.0 as the release at which `0.3` and `0.4` are retired (ADR 0145, #2938) and tells their users to move to `0.5`;
   - the flip commit, after a green night on the commit before it: `Edition::is_preview`, `spec/13 §5`, `§6` and `§7`, the guide's edition page, and the `preview` gate's stable mode (rule 19).

   The night run validates the flip commit, evidence note 2 is written and signed, and the Owner tags it.

## Conformance

- **The version.** After the release, `una --version` prints no `preview:` line, or `preview: 0.6` when edition `0.6` is open, and `--json` gives `"preview":[]` or `["0.6"]`. A test pins that the `preview:` line and the markers of `spec/13 §7` name the same editions (ADR 0121 implementation plan, step 3).
- **The report.** For one package of each of `0.3`, `0.4` and `0.5`, the report's `edition` section has `"preview": false` and `preview_constructs: []`. The human line is `edition: 0.4`, with no "(preview)".
- **The `preview` gate as a differential (G6).** Each with a test of the gate itself:
  - a case whose expected output is unchanged, but whose trace, obligation status or report value differs between the two binaries, fails it;
  - a new case that the previous binary rejects and the candidate accepts fails it;
  - a byte-identical renamed case passes it;
  - a difference only in a field of the volatile list passes it;
  - a wall-clock `unknown` that persists after one re-run makes it INCOMPLETE.
- **The `preview` gate in stable mode** (rule 19).
  - A difference in a `0.4` case justified by a "stricter" entry fails it.
  - A difference justified by a "soundness fix" entry with no lane S card, or with a review file whose verdict is not `pass` or names another commit, fails it.
  - A difference justified by a "security fix" entry with a lane S card and a `verdict: pass` review on the fix's merged head passes it.
  - A difference justified by a "conformance fix" entry with the same lane S evidence and a cited spec rule passes it; without the lane S evidence it fails.
  - A "solver" entry passes it only when every obligation of the corpus keeps its status and the lock is the only other difference; an obligation whose status changes fails it.
  - A difference of a `0.6` case passes it under the preview rules.
  - U7017 alone at the `edition` line passes it from the release ADR 0145 names, and fails it before that release.
  - U7017 at the `edition` line of a dependency of `0.4` in a `0.5` case passes both stages from that release; a U7017 anywhere else, or on a run's standard output or in the report, fails it.
  - At ADR 0145's retirement release only, the deletion of an item that holds a package of `0.3` or `0.4` passes with "retired (ADR 0145)"; a change of any other item fails it.
- **The fragments (G9).** A fragment without `editions:` or `kind:` fails the test; a fragment with `editions: 0.4` and `kind: none` fails it.
- **The flip at the stabilizing release** (Appendix A item 2). Changes to the `preview` values and to `preview_constructs`, and only those, pass at the stabilizing release. Any other difference of a `0.3` to `0.5` case at that release fails.
- **Settled meaning.** The case that pins L and KB (G3) passes in both engines on arm64 and x86-64.
- **Unchanged behavior.** Every program of the G6 corpus gives byte-identical compared output across the stabilizing release, except the values of the flip.

## Appendix A. Amendment to ADR 0121, appended on acceptance

The amendment below was appended to ADR 0121 on 2026-12-10, with the same text, as its `## Amendment (2026-12-10, Accepted)` section. The decided text of ADR 0121 does not change.

The amendment is appended to ADR 0121 as its amendment of 2026-12-10, "editions `0.3`, `0.4` and `0.5` become stable together (ADR 0144)". Its text is not repeated here; ADR 0121 holds it.

## Appendix B. Evidence table (completed by evidence notes 1 and 2, rule 15a)

This table is the template the two notes fill. It is not edited after the record lands.

| Gate | Evidence | Up to v0.7.1 (note 1) | Gated commit (note 2) | Reviewer (role) |
|---|---|---|---|---|
| G1 | Classification table; script output and SHA-256; amendments | table, script run | script run | |
| G2 | `tests` (ledger, editions); `docs`; una-by-example anchor test output | | all | |
| G3 | ADR 0120 amendment; `unsettled` empty; pin case on arm64 and x86-64 | amendment | runs | |
| G4 | Board queries (1) and (2), output and SHA-256; classification of (2); fix commits; the two residuals restated | fix commits | queries | |
| G5 | #2901, #2902 tests in `tests`; U7007 cases | | runs | |
| G6 | `preview` PASS for v0.6.6, v0.7.0, v0.7.1; corpus size; volatile list SHA-256; log SHA-256 | three releases | v0.7.2 (flip only) | |
| G7 | `formal` PASS; coverage script output; re-check log of 0.4-8 and 0.4-13; Appendix C | statement, re-check | numbers | |
| G8 | `hunt`, `hunt-linux-arm64`; round and sweep records in `docs/validation/hunt/` with hashes; per-cluster counters | rounds, sweeps | gates, last rounds | |
| G9 | Fragment fields of v0.6.6 to v0.7.2; start of the period and its reason; the two committer times; release records | v0.6.6 to v0.7.1 | v0.7.2 | |

The residuals of G4 are restated here, each with its record and where the report or guide lists it:
- the timing residual at `internal` that #1708 would close: ADR 0117; the report's `information.timing`;
- the missing per-peer share of servers: ADR 0123, amendment of 2026-11-02 (decision 5); the guide's page on server budgets.

The `quiet` step and the entries of `out_of_model` are not residuals of G4 (decision 82, questions 10 and 11). Appendix C states them under G7.

## Appendix C. The formal coverage statement

The text of §5.1 of the formal coverage statement (issue #2914), with its placeholders filled from the coverage script on the gated commit, with any row that lands before the freeze (#601, `F64` as an opaque scalar, #563) moved to "covers", with the `quiet` step stated as "argued, not proven", and with the entries of `out_of_model` restated.

## What was not verified when this record was accepted

- Every card number and state comes from local records (the plan, the hunt plan, the Owner's decisions). GitHub was not read. Card states are **unverified**.
- That the conformance suite has no expected output with `"preview": true` (one `git grep` on `origin/main` found none in `tests/conformance`). If cases do capture it, Appendix A item 2 covers them.
- The settlement draft says `F32` and `Complex` have not landed. The ledger on `origin/main` has entries for both (`ledger.rs`, entries "F32" and "Complex"). This record follows the ledger. The settlement draft's item 5 needs a correction before its acceptance.
- The counts of conformance manifests per edition, the hunt sizes and floors, and the formal coverage counts are scout counts or estimates from the source drafts, not runs. The round floors (2,000 per edition) are a choice of this revision, not measured against the families' sizes; issue #2907 checks them.
- That `changelog.d/` fragments have no machine-readable fields today: the fragments read on `e46b56581` are plain Markdown bullets.
- That the solver pin works as the review states (`spec/12 §9` rule 1, `spec/13 §7`, U5003); this record relies on the review's reading.
- That `docs/validation/` is the right tracked home for hunt round records: it holds release summaries today (`docs/validation/<version>.md`); issue #2907 may choose `docs/plan/` instead, as long as the path is tracked on `main`.
- No cargo, no `gh`, no gate and no hunt was run for this record.

## Amendment (2026-12-17): releases when ready, not weekly; the record's dates are deadlines or earliest dates, and its durations are times (the definition of a release, rules 1, 13 and 15a, gates G6, G8 and G9, change C16, Owner decisions 117, 119 and 123, #3270)

- Status: Accepted (2026-12-18) by the Owner, decision 123, with the recommended answer to each question put with it; item 8 is one of those answers. Records Owner decision 117 of 2026-12-17, items 6, 7 and 8 (an increment is done when its compiler cards are done; the candidate run starts by day or by night; release when ready, with no weekly cadence), with decision 116 item 6, decision 119 (A4 and A6) and decision 123 item 2 (G8 over the shipped targets, item 9). Written on 2026-12-17 for #3270. The accepted text of this record above this amendment is unchanged; where they differ, this amendment governs.
- Issue: #3270.

**Why.** The Owner decided on 2026-12-17 that a release is cut as soon as the cards of its increment are done, on any day, with no weekly cadence: "if it takes one hour to finish a whole release, then let it be released in one hour".

This record does three things that no longer fit:
- it defines "a release" as a weekly stable increment;
- it dates its releases on the weekly Friday calendar of decisions 29, 37, 39 and 77;
- it counts weeks as increments in rule 13, and ties the flip to a night run and to the daily train, which decision 119 defers to 1.0.

Under the new cadence these readings either say nothing or shorten what they protect. This amendment restates each one in dates or in times, so that no duration this record gives users or its evidence becomes shorter.

**The change.**

1. **A release.**
   - **Old (section B, :140):** "'A release' is a weekly stable increment, gated with a PASS release record and tagged by the Owner."
   - **Reads:** "'A release' is a stable increment, gated with a PASS release record and tagged by the Owner. It is cut on any day, as soon as the una compiler cards of its increment are done (Owner decisions 116 item 6, 117 items 6 and 8). An increment that does not change the product is not tagged and is not a release (decision 119, A6)."
   - **Old (C1, :69):** "the previous weekly tag's `una`". **Reads:** "the previous release's `una`".
   - **Old (C7, :75):** "at least one weekly stable release". **Reads:** "at least one release".
   - **Old (C7, :75):** "Only weekly stable tags count as releases or as 'the previous tag'". **Reads:** "Only the tags of releases count as releases or as 'the previous tag'".
   - A nightly-channel tag stays outside the definition, as before.

2. **The stabilizing release (rule 1, :131).**
   - **Old:** "Editions `0.3`, `0.4` and `0.5` become stable at release **v0.7.2**, the increment R0.7.2 of `main` (release PR on Friday 2027-02-26, tag by the Owner), if gates G1 to G9 of section B hold on its gated commit. Otherwise they become stable at the release that rule 13 names."
   - **Reads:** "Editions `0.3`, `0.4` and `0.5` become stable at the first release, R0.7.2 or later, whose gated commit is no earlier than 2027-02-26 and at which gates G1 to G9 of section B hold (tag by the Owner). An increment released earlier ships these editions as previews. If a gate does not hold, they become stable at the release that rule 13 names."
   - No ready release is held back for this date. The date only bounds which release may be the stabilizing one. That keeps the public wording "the end of February 2027 at the earliest" (Deciders, :13) and the arithmetic of ADR 0145.

3. **The calendar in this record.**
   - **What the dates mean.** Each pair of a version and a date in this record comes from the weekly calendar of decision 77. Each date is a deadline or an earliest date, with no condition. Each version is the planned label of an increment. When a label and a date part, the date governs.
   - **Counts are planning.** Counts derived from the calendar are not floors: "four January releases" (:220), "three releases" (:440), and "v0.6.6, v0.7.0 and v0.7.1" as the quiet releases (:13, :257). The floor is G9's "at least one release" (:253). The ranges that set the scope of a check are restated in item 4.
   - **Deciders (:13).** Stays as written. It records decision 77's plan, read as this item says.
   - **Related (:18).**
     - **Old:** "retirement at v0.9.0 (2027-04-16) at the earliest, the warning U7017 from v0.7.3".
     - **Reads:** "retirement at v0.9.0 at the earliest and not before 2027-04-16, the warning U7017 from the first release after the stabilizing release".
   - **Plain words, "How long" (:33).**
     - **Old:** "until **v0.9.0 (2027-04-16) at the earliest**" and "From v0.7.3, every release warns about it."
     - **Reads:** "until **v0.9.0 at the earliest, and not before 2027-04-16**" and "From the first release after the stabilizing release, every release warns about it."
   - **Plain words, "When" (:34).**
     - **Old:** "At v0.7.2 (2027-02-26) at the earliest".
     - **Reads:** "At v0.7.2 at the earliest, and not before 2027-02-26".
   - **G6, Deadline (:220).**
     - **Old:** "First run at v0.6.1 against v0.6.0, so it has four January releases to settle."
     - **Reads:** "First run at v0.6.1 against v0.6.0, and no later than 2027-01-01, so that it runs for at least four weeks before the planned start of the quiet period."
     - This is a deadline, as before, not a condition of the gate.
   - **G9, the planned slot (:257).**
     - **Old:** "The last changing release is v0.6.5 (2027-01-29). The quiet releases are v0.6.6, v0.7.0 and v0.7.1. The stabilizing release is v0.7.2 (2027-02-26), 28 days later: the minimum, with no slack. The slot holds only if v0.7.2's release PR merges no earlier in the day than v0.6.5's did, and if saturation holds by v0.6.5's gated commit."
     - **Reads:** "The plan is: last changing release v0.6.5 (2027-01-29); quiet releases v0.6.6, v0.7.0 and v0.7.1; stabilizing release v0.7.2 (2027-02-26), 28 days later, with no slack. These labels and dates are planning. The stabilizing release is the release that rule 1 names, as this amendment's item 2 reads it, and the length of the period is G9's, by the committer times of the commits on `main`."
   - **How long they are served (:308).**
     - **Old:** "(v0.9.0, 2027-04-16, at the earliest, …".
     - **Reads:** "(v0.9.0 at the earliest, and not before 2027-04-16, …".

4. **The scope of G6 and G9 (the quiet period).**
   - **G6, how it is confirmed (:218).**
     - **Old:** "The release record of each of v0.6.6, v0.7.0, v0.7.1 and v0.7.2 shows `preview` PASS, with zero differences in these editions (at v0.7.2, only the flip), …"
     - **Reads:** "The release record of each release whose gated commit falls in the quiet period, and of the stabilizing release, shows `preview` PASS, with zero differences in these editions (at the stabilizing release, only the flip), …"
     - The rest of the sentence is unchanged.
   - **G9, how it is confirmed (:259).**
     - **Old:** "The fragments of v0.6.6 to v0.7.2 on the gated commit name none of these editions".
     - **Reads:** "The fragments of every release whose gated commit falls in the quiet period, and of the stabilizing release, on the gated commit, name none of these editions".
   - **G9 (:260).** "G6 found zero differences for each of those releases" is unchanged. "Those releases" is the set of :259 as read above.
   - **Appendix B, header (:433).**
     - **Old:** "Up to v0.7.1 (note 1)". **Reads:** "Up to note 1 (rule 15a)".
   - **Appendix B, row G6 (:440).**
     - **Old:** "`preview` PASS for v0.6.6, v0.7.0, v0.7.1; corpus size; volatile list SHA-256; log SHA-256 | three releases | v0.7.2 (flip only)".
     - **Reads:** "`preview` PASS for each release whose gated commit falls in the quiet period; corpus size; volatile list SHA-256; log SHA-256 | those releases up to note 1 | the stabilizing release (flip only)".
   - **Appendix B, row G9 (:443).**
     - **Old:** "Fragment fields of v0.6.6 to v0.7.2; … | v0.6.6 to v0.7.1 | v0.7.2".
     - **Reads:** "Fragment fields of every release whose gated commit falls in the quiet period, and of the stabilizing release; … | those releases up to note 1 | the stabilizing release".

5. **When a check fails (rule 13).**
   - **Old (:271):** "With weekly increments, that is X plus four at the earliest. For example, a fix in v0.6.6 (2027-02-05) moves the release to v0.7.3 (2027-03-05) at the earliest."
   - **Reads:** "The number of increments between X and the new release is not fixed. For example, a fix in a release whose gated commit is on 2027-02-05 moves the stabilizing release to the first release, no earlier than 2027-03-05, whose gated commit is at least 28 × 24 h and at least one release after that gated commit, and at which every gate holds."
   - **Old (:272):** "ADR 0145's retirement release moves by the same number of weeks (ADR 0145 rule 2), by its own dated note."
   - **Reads:** "ADR 0145's retirement release moves with it, because ADR 0145's floors (a) and (b) are times measured from the stabilizing release and from the first release with the warning (ADR 0145 rule 2, its amendment of 2026-12-17). A dated note on ADR 0145 still names it."
   - **Old (Consequences, :354):** "the date moves by whole weeks (rule 13)".
   - **Reads:** "the date moves by at least the time rule 13 gives".

6. **Evidence note 1 (rule 15a).**
   - **Old (:276):** "**Note 1,** by 2027-02-19 (R0.7.1): every row of Appendix B with its evidence up to the gated commit of v0.7.1, with commit SHAs and SHA-256 of logs."
   - **Reads:** "**Note 1,** by 2027-02-19: every row of Appendix B with its evidence up to the gated commit of the latest release before the note, with commit SHAs and SHA-256 of logs. If the stabilizing release's gated commit is later than 2027-02-26, a further dated evidence note brings every row up to the latest release before it, no later than 7 × 24 h before that gated commit."
   - **Old (Date line, :12):** "one by 2027-02-19 (increment R0.7.1)". **Reads:** "one by 2027-02-19, with a further one under rule 15a if the stabilizing release is later".
   - **Old (C9, :77):** "one with the evidence up to v0.7.1, by 2027-02-19". **Reads:** "one with the evidence up to the latest release before it, by 2027-02-19".
   - **Old (Implementation plan step 5, :391):** "Evidence note 1 by 2027-02-19 (R0.7.1)". **Reads:** "Evidence note 1 by 2027-02-19 (rule 15a, as this amendment's item 6 reads it)".

7. **The candidate run replaces the night run and the train (change C16, G9, rule 13, Implementation plan step 6).**
   - **Old (C16, :84):** "after the night run on the commit before it is green". **Reads:** "after the candidate run on the commit before it, by day or by night, is green".
   - **Old (G9, :264):** "A red night that skips a day's train does not restart the period." **Reads:** "A red candidate run that holds a release does not restart the period."
   - **Rule 13, the flip (:270).**
     - "night run" reads "candidate run, by day or by night", in both places.
     - **Old:** "If the night run of the flip commit is red, process v6 applies: the train skips, the flip is reverted first, and the date moves by this rule."
     - **Reads:** "If the candidate run of the flip commit is red, the flip is reverted first, the release waits, and the date moves by this rule."
   - **Implementation plan step 6.**
     - **Old (:394):** "after a green night on the commit before it". **Reads:** "after a green candidate run on the commit before it".
     - **Old (:396):** "The night run validates the flip commit". **Reads:** "The candidate run validates the flip commit".
   - **The basis.** Decision 117 item 7 says the candidate run starts as soon as the increment's work is done, by day or by night. Decision 119 A4 makes revert first the rule. Decision 119 A6 defers the daily train to 1.0.
   - **No gate changes.** The candidate run is the full release gate set, and its timing gates still need a quiet Mac (decision 117 item 7).
   - **G8 changes only as item 9 says.** G8's rounds (the hunt's nightly exploratory run, :237, :240, :245) are unchanged.

8. **The differential through the quiet period (G6 and G9).** In every span of 7 × 24 h of the quiet period, at least one run of the `preview` gate by `scripts/release-gates.sh`, on a head of `main` against the latest release, finds zero differences in these editions. A release's own run counts. A run that finds a difference restarts G9 at the release that ships the change, as G9's restarts do (:254). Each run's log and its SHA-256 are cited by evidence note 1 or note 2.
9. **G8 and the shipped targets (Owner decision 123, item 2).** G8 reads over the shipped targets of `scripts/release-targets.txt` (today `aarch64-apple-darwin` only): it requires the hunt on each shipped target, and `hunt-linux-arm64` returns with Linux (ADR 0124, amendment of 2026-12-17). The hunt keeps running on the Mac at each candidate.

**What does not change.**
- Gates G1 to G9, except as items 8 and 9 say, and every threshold: 14 rounds and 2 sweeps at least a week apart, and the quiet period of at least 28 × 24 h with at least one release, gated commit to gated commit.
- No gate is waived (rule 13). Security comes before schedule (rule 14).
- The frozen surface (rule 16) and the evidence the gate checks (rule 19).
- A nightly-channel tag is never a release.
- Note 2 is signed by the Owner before the tag. Tags, releases and publication stay the Owner's alone.
- Solver `unknown` stays an error. A persistent wall-clock `unknown` makes the differential INCOMPLETE.

**Cost.**
- No algorithm, run-time work or binary changes.
- No release is held for a date. The stabilizing release is the first release that meets rule 1's earliest date and every gate.
- No duration this record gives users or its evidence becomes shorter.
- An extra evidence note is needed if the stabilizing release comes after 2027-02-26.
- Item 8 costs at most one `preview` run, one pass over the G6 corpus, in each span of 7 × 24 h of the quiet period with no release.

## Amendment (2026-12-20, Accepted): gate G1, records that have not landed in full (rule 4, Owner decisions 157 and 168, #3356)

- Status: Accepted by the Owner on 2026-12-21, decision 170, in one act with the amendments of 2026-12-20 to ADR 0120 and ADR 0123. It records Owner decisions 157 of 2026-12-20 and 168 of 2026-12-21. The accepted text of this record above this amendment, and its amendment of 2026-12-17, are unchanged. Where they differ, this amendment governs. It changes no gate, no deadline and no rule of any edition. It corrects G1's list of what holds (:146-150), and states how rule 4 counts a record that has landed in part.
- Issues: #3356 (the classification table of G1), #3366 to #3373, #3382, #3383.

**Why.** The table that G1 requires (`docs/plan/editions-0.3-0.5-adr-classification.md`, #3356) classifies each record against the code. It found parts of three records that G1's list names as landed that have not landed:
- ADR 0114, at :146;
- ADR 0123, at :147;
- ADR 0120, at :148.

Owner decision 157 settles the parts of ADR 0114 and ADR 0120 that the table found, and TLS serving in ADR 0123; Owner decision 168 settles two more parts of ADR 0123, `faults()` with its event and the `within` of the `serve` section, which the fidelity review of these texts found (the table's row 0123 named TLS only).

**The change.**
1. **G1, how a record counts.** A record that binds these editions counts for G1 when each part of it that binds them has landed, or a dated amendment in its own file moves that part. This is how rule 4's "has landed, or a dated amendment moves it" reads for a record that has landed in part.
2. **ADR 0114 (:146).** Its range sugar with float bounds has not landed (`docs/spec/29-numerics.md:11`, :444). It is not moved. It is built by the freeze (#3366). Until #3366 merges, the table classes ADR 0114 open. If it misses the freeze, G1 fails and rule 13 applies; nothing moves by this text.
3. **ADR 0123 (:147).**
   - **Old:** "Landed in `0.4`: ADRs 0116, 0117, 0122 and 0123."
   - **Reads:** "Landed in `0.4`: ADRs 0116, 0117, 0122 and 0123, except TLS serving of `serve:https://` grants, `faults()` with the event of a contained fault, and the `within` of the `serve` section of `ita.una`, which ADR 0123's amendment of 2026-12-20 moves to edition `0.6`."
4. **ADR 0120 (:148).**
   - **Old:** "Landed in `0.5`: ADRs 0119, 0120, 0126 and 0137. The Target lines of 0119 and 0120 still say `0.4`; their amendments moved them to `0.5`."
   - **Reads:** "Landed in `0.5`: ADRs 0119, 0120, 0126 and 0137, except the dense element types `F32`, `Complex[F64]` and `Complex[F32]` and the `simd required` clause, which ADR 0120's amendment of 2026-12-20 moves to edition `0.6`. The Target lines of 0119 and 0120 still say `0.4`; their amendments moved them to `0.5`."
   - The other parts of ADR 0120 that have not landed are built by the freeze (#3366 to #3370). Until they merge, the table classes ADR 0120 open.
5. **Moved by dated amendments (:150).**
   - **Old:** "Moved by dated amendments: ADR 0111 (arenas) and ADR 0141 (elementary functions of `F64`) to edition `0.6`; ADR 0130 to edition `0.8` (its amendment of 2026-11-06)."
   - **Reads:** "Moved by dated amendments: ADR 0111 (arenas) and ADR 0141 (elementary functions of `F64`) to edition `0.6`; ADR 0130 to edition `0.8` (its amendment of 2026-11-06); ADR 0120 (the dense element types `F32`, `Complex[F64]` and `Complex[F32]`, and `simd required`) and ADR 0123 (TLS serving of `serve:https://` grants, `faults()` with its event, and the `within` of the `serve` section of `ita.una`) to edition `0.6`, by their amendments of 2026-12-20."
   - The move of ADR 0111 and ADR 0141 holds once each file carries a dated amendment that moves it to edition `0.6`, as :150 states. Another edition needs its own amendment of this record.

**What does not change.**
- Gates G1 to G9 and their deadlines. The freeze is still 2027-01-29 22:00, and amendments are accepted by 2027-01-08 (:158).
- No rule of editions `0.3` to `0.5` changes, and no result of a program changes, so G9 sees no entry (:141).
