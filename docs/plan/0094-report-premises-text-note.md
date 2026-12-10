# Note, not an ADR: the text form of `una report`'s host premises

- Status: Accepted by the Owner on 2026-12-10 (decision 84)
- Decision 84, item 4: yes to questions 1 and 2, written in below as decisions 1 and 2. Card 1 lands before the v0.6.5 freeze, in increment R0.6.4, and G6 keeps comparing the text form of the report. The `HttpServer` premise gets its own card in the ADR 0094 area.
- Date: 2026-12-10 (proposed and accepted the same day)
- Source: gap 4 of the language gaps found by the covenant example of 2026-12-10. An adversarial review of 2026-12-10 (finding N-M1) is folded in: the Edition section quotes rule 16 of ADR 0144 correctly, and the deadline follows from it.
- Related: ADR 0094 rule 5, `docs/spec/13-diagnostics-and-abi.md` §6 (`premises`), ADR 0121 rule 6, ADR 0144 (the stabilizing record) rule 16 and gate G6.

## Why a note and not an ADR

The behaviour is already specified, and it is not a language construct.
- **ADR 0094 rule 5** puts H5 in "the build report's Assumed zone (`spec/13 §6`) with every operation label it is used for". It does not fix the text form.
- **`docs/spec/13-diagnostics-and-abi.md` §6**, the `premises` paragraph, fixes both forms:
  - the JSON `{"id", "statement", "used_for"}` in the order H1, H2, H3, H4, `Env`, H5;
  - "A premise the package does not use is listed with `[]`: the set of premises is the model's, not the package's";
  - the text form `assumed of the host:`, one line per premise, `H1: used for Files.read`, or `used for nothing`.

  That text came in with #1395 (`2782c2db5`, 2026-11-02), not with an ADR.
- **`crates/una-cli/src/report.rs`**, at about lines 1572-1578, prints exactly that: `id` and `used for ...`, with no statement.

So the example saw specified behaviour. Listing every premise is by design. The defect is in presentation:
- the text form drops the statement that the JSON carries;
- "used for nothing" reads as "useless", when it means "this package does not rely on it";
- no guide page explains the premises (`docs/guide/una-for-agents.md` only names them).

The change is a spec text edit plus a CLI and test change through a card, with no ADR.

## Edition

**No new edition, but a change to editions `0.3` to `0.5` under ADR 0144 (the stabilizing record), with a deadline.**
- The JSON form, `una.report/2`, is unchanged byte for byte, so no report key or value moves.
- ADR 0144 does **not** freeze keys only. Rule 16 freezes "the result of a program they accept (status, output, trace, the status of each obligation, and the values of the report and the Core export)". Its G6 item 3 compares "the report and the Core export" byte for byte, minus the declared volatile fields, and exempts only the message text of diagnostics.
- If the G6 corpus runs the text form of `una report` (not established), this change is a difference in these editions. Then:
  - merged by the freeze of the last changing release, v0.6.5 (2027-01-29 22:00, decision 77 item 1), it is an ordinary change of the changing period, with an entry under the ADR 0121 rule 6 heading of each of editions `0.3`, `0.4` and `0.5`, kind "a key or value of the report";
  - merged in the quiet period (v0.6.6 to v0.7.1), it restarts the quiet period (G9), which moves the stabilizing release;
  - after v0.7.2, no kind of rule 19 covers it, so it could not land for these editions at all.
- Neither the text form nor `premises` depends on the edition: the key is listed "for a package of every edition".

**Decided: card 1 merges before the v0.6.5 freeze, 2027-01-29 22:00**, and G6 keeps comparing the text form of the report as well as `--json`. That is the stricter design: the gate sees every form a reader sees, and the human text then has the stable editions' promise from v0.7.2.

**Fallback, only if card 1 misses the freeze:** the `preview` gate card (#2888) defines G6's report comparison over `una report --json` only and lists the text form in the committed list of what is not compared, with its reason, so the text change can land later without restarting G9. This weakens G6, so it needs the lane S review that G6 item 3 of ADR 0144 requires for a change to its volatile list, and the Owner's decision.

## Decision on the text form

**Print the statement, say "not used by this package", and explain the premises in the guide.**

The text form of the `premises` section, in every edition:

```text
assumed of the host (premises of the model; assumed, never proven):
  H1: not used by this package. Whether a read fails depends on the path and on which files exist, not on their content.
  ...
  H4: used for Http.get, Http.post. Every successful HTTP response is a `Response`.
```

- The statement is the text of `spec/13 §6`, as the JSON carries it.
- The order and the `used for` list are unchanged.
- `una fmt` and wrapping rules do not apply: this is CLI output.

Options considered:
1. **Chosen:** print the statement, and the line "not used by this package".
2. **Print only the premises used, and a count of the others.** Rejected: it conflicts with "the set of premises is the model's", and the text and JSON would differ in content.
3. **Change nothing in the CLI, and document it only.** Rejected: the line stays misleading where people read it.
4. **Land the text change at any time, and exclude the text form from G6.** Rejected as the default: it narrows the gate to make a presentation change convenient. Kept only as the fallback above.

## Soundness, complexity

- **Soundness:** no change. This is output only. No rule, obligation or label changes.
- **Complexity:** O(p) lines for the `p = 6` premises, which is constant. Each statement is a fixed string, so cost is linear in the output.

## Diagnostics

None. No code changes and no message of a diagnostic changes.

## Conformance and tests

- **Must accept:**
  - The text report of a package that uses only `HttpServer` lists all six premises, each with its statement and "not used by this package".
  - A package that uses `Files.read` shows `H1: used for Files.read`, then the statement.
- **Must keep:** `una report --json` is byte-identical for the same package, before and after.
- **G6:** the text form of `una report` is in the G6 corpus outputs (decision 1), and the differential of the release that carries card 1 lists the text change as the one expected difference, under its changelog entry.
- `crates/una-cli/tests/abi.rs` changes to the new lines. The gap list puts the test that holds the current text near lines 1003 and 1010-1013; I did not re-read them on `fdd79e1f69fb`.

## Cards

Card numbers are given when the cards are filed.
1. **`una report`: print each host premise's statement, and say "not used by this package".**
   - The `spec/13 §6` sentence on the text form.
   - `report.rs`, and `abi.rs`.
   - Not lane S.
   - **Deadline:** merged before the v0.6.5 freeze, 2027-01-29 22:00, with the changelog entry for editions `0.3`, `0.4` and `0.5` described under Edition.
   - Tell the `preview` gate card (#2888) that the text form of `una report` is a compared output.
2. **Docs: a guide section on the host premises.**
   - One sentence per premise, and a package that relies on it.
   - Which premises a serving package relies on.
   - Links from `una-for-agents.md`, `known-limits.md` and `docs/security/tcb.md`.
3. **Model: a host premise for `HttpServer`, in the ADR 0094 area** (decision 2). A record first, since a new premise changes the model; then the `spec/13 §6` list, the report and its tests.

## Decisions

1. **Card 1 lands before the v0.6.5 freeze, 2027-01-29 22:00, in increment R0.6.4, and G6 keeps comparing the text form of the report** (question 1). Rule 16 of ADR 0144 freezes the values of the report, not only its keys, so after the freeze the text change either restarts the quiet period or, after v0.7.2, cannot land. Comparing `--json` only is the fallback if card 1 slips, and it needs a lane S review and the Owner's decision.
2. **A premise for `HttpServer` gets its own card in the ADR 0094 area** (question 2). H3 and H4 cover the `Http` client; the server's host is under `tcb`, and its peers are under `out of model`. A new premise is a change to the model and needs a record, so card 1 does not decide it.

## Not verified at acceptance

- Nothing was run.
- The `report.rs` line numbers are from `git grep` on `fdd79e1f69fb`. The `abi.rs` lines were not re-read.
- Whether the text form of `una report` is covered by any snapshot outside `abi.rs`, and whether the G6 corpus runs the text form of `una report`, are not established; the decisions hold either way.
