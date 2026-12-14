# The hunt's regression corpus

Every confirmed reproducer of a finding of the security hunt is a pinned case of the `hunt` gate,
with the verdict its fix gives it, unless an equal conformance case exists (#2877, ADR 0121 rule
15 item 8). `hunt/corpus.py` judges each case; `python3 -B -m hunt corpus --una PATH --out DIR`
runs the corpus alone, and the gate runs it as a section (`docs/release-gates.md`, "The hunt
gate's regression corpus").

Each case is a directory here, the reproducer's package as the hunt wrote it, and a row of
`cases.json`: its card, its advisory when it has one, its edition, the finding, the command that
judges it (`check`, `run` or `exit`), the verdict pinned for it, and the SHA-256 of its files
(`corpus.digest`). The cases are written in editions 0.3 to 0.5 only: editions 0.1 and 0.2 leave
the hunt gate (#2879).

## The cases

One line per case, with its card. An advisory's card is the public pull request that fixed it,
or, where the fix has no public number, the release card its advisory cites.

| Case | Card | Edition | Pinned verdict |
|---|---|---|---|
| `sa032-keys-handler-secret-bit` | #3058 (UNA-SA-032) | 0.5 | check rejects: U4009 twice |
| `sa032-keys-handler-file-length` | #3058 (UNA-SA-032) | 0.5 | check rejects: U4009 twice |
| `sa033-within-server` | #2856 (UNA-SA-033) | 0.5 | check rejects: U4003 at the `start` |
| `sa033-within-server-twin` | #2856 (UNA-SA-033) | 0.5 | check rejects: U4003 at the `start` |
| `sa033-first-of-server` | #2856 (UNA-SA-033) | 0.5 | check rejects: U4003 at the `start` |
| `sa033-first-of-server-twin` | #2856 (UNA-SA-033) | 0.5 | check rejects: U4003 at the `start` |
| `sa033-together-server` | #2856 (UNA-SA-033) | 0.5 | check rejects: U4003 at the `start` |
| `sa033-together-server-twin` | #2856 (UNA-SA-033) | 0.5 | check rejects: U4003 at the `start` |
| `sa034-attempt-payload-0-3` | #2858 (UNA-SA-034) | 0.3 | check rejects: U5001 at three `attempt` sites |
| `sa037-serve-in-boundary` | #2854 (UNA-SA-037) | 0.5 | check rejects: U7008 at `serve module` |
| `sa037-drive-in-dependency` | #2854 (UNA-SA-037) | 0.5 | check rejects: U7008 at `drive module` |
| `2861-drive-init-ungranted` | #2861 | 0.5 | `una run` rejects: U3012 at the `uses` of `init` and `step` |
| `2862-negated-paren-literal` | #2862 | 0.5 | check rejects: U5001 at `-(5)` |
| `2862-negated-private-constant-u8` | #2862 | 0.5 | check rejects: U5001 at `-one` |
| `2862-negated-private-constant-i8` | #2862 | 0.5 | check rejects: U5001 at `-least` |
| `2864-opaque-predicate-within-contradiction` | #2864 | 0.5 | check rejects: U2015 at the `within` |
| `2905-ita-update-unparsed` | #2905 | 0.5 | `una ita update` exits 2, "does not parse" |

A twin is the same program with another value of its secret literal, the pair the hunt ran to
show a difference at run time. The check judges both alike, and both are pinned.

## Reproducers that a conformance case equals

These reproducers add nothing: the conformance case named is the same program, up to names,
literals, comments and a `main` that only runs it, with the faulting construct at the same kind of
site, in the same edition, and it expects the verdict of the fix. The reproducer is named as the
hunt named its package.

| Reproducer | Card | Equal case |
|---|---|---|
| `of_raise_late` | #2853 (UNA-SA-031) | `tests/conformance/security/of_raise_final_lambda` |
| `of_raise_self` | #2853 (UNA-SA-031) | `tests/conformance/security/of_raise_final_lambda` |
| `of_raise_late_named` | #2853 (UNA-SA-031) | `tests/conformance/security/of_raise_final_function` |
| `of_raise_late_e0_3` | #2853 (UNA-SA-031) | `tests/conformance/security/of_raise_final_lambda_0_3` |
| `of_raise_late_e0_4` | #2853 (UNA-SA-031) | `tests/conformance/security/of_raise_final_lambda_0_4` |
| `keys_handler_internal_to` | #3058 (UNA-SA-032) | `tests/conformance/security/via_host_keys_with_on_call` |
| `keys_handler_extracts_length_run` | #3058 (UNA-SA-032) | `tests/conformance/security/via_host_keys_with_in_callee` |
| `autoanswer_within_callee` | #2856 (UNA-SA-033) | `tests/conformance/security/server_start_cancel_within_secret` |
| `autoanswer_first_of` | #2856 (UNA-SA-033) | `tests/conformance/security/server_start_cancel_first_of_secret` |
| `autoanswer_together_cancel` | #2856 (UNA-SA-033) | `tests/conformance/security/server_start_cancel_together_secret` |
| `pf_e05` | #2858 (UNA-SA-034) | `tests/conformance/verification/attempt_payload_if_block` |
| `fnflow_edit` | #3058 (UNA-SA-035) | `tests/conformance/verification/fn_store_collection_refuted` |
| `pr_stores` | #3058 (UNA-SA-035) | `tests/conformance/verification/fn_store_collection_shapes` |
| `a4_alias` | #3058 (UNA-SA-035) | `tests/conformance/verification/fn_store_kind_alias` |
| `ever_frame` | #2855 (UNA-SA-036) | `tests/conformance/verification/ever_frame_on_stop` |
| `swap` | #2855 (UNA-SA-036) | `tests/conformance/verification/ever_frame_on_stop` |
| `map_len` | #2855 (UNA-SA-036) | `tests/conformance/verification/ever_frame_on_stop` |
| `b02_drive_is_boundary` | #2854 (UNA-SA-037) | `tests/conformance/project/drive_in_boundary` |
| `d03_serve_in_dependency` | #2854 (UNA-SA-037) | `tests/conformance/project/serve_in_dependency` |
| `d09_console_handler_via_policy` | #2857 (UNA-SA-038) | `tests/conformance/security/boundary_install_via_policy_dependency` |
| `b04_console_handler_via_policy_boundary` | #2857 (UNA-SA-038) | `tests/conformance/security/boundary_install_via_policy` |
| `p01_given_test_via` | #2857 (UNA-SA-038) | `tests/conformance/security/boundary_given_via_policy` |
| `a01_drive_no_grants_run` | #2861 | `tests/conformance/authority/drive_run_ungranted` |
| `neg_const_u8` | #2862 | `tests/conformance/verification/fixed_width_negated_atom_refuted` |
| `neg_const_i8` | #2862 | `tests/conformance/verification/fixed_width_negated_atom_refuted` |
| `neg_paren_u8` | #2862 | `tests/conformance/verification/fixed_width_negated_atom_refuted` |
| `checked_refined_param` | #2863 | `tests/conformance/verification/checked_predicate_obligations` |
| `c01_keys_handler_state_lowered` | #2865 | `tests/conformance/security/keys_handler_answer_from_state` |
| `ever_within_acquire_secret` | #2866 | `tests/conformance/security/for_ever_within_acquire_secret` |
| `ever_within_acquire_secret_key3` | #2866 | `tests/conformance/security/for_ever_within_acquire_secret` |
| `ever_within_next_secret` | #2866 | `tests/conformance/security/for_ever_within_next_secret` |
| `measured_wrapping_mul_label` | #2867 | `tests/conformance/security/units_method_argument_label` |
| `measured_wrapping_add_label` | #2867 | `tests/conformance/security/units_method_argument_label` |
| `measured_shift_label` | #2867 | `tests/conformance/security/units_method_argument_label` |
| `a-notes-ceiling` | #2869 | `tests/conformance/security/ceiling_escape_a_notes_ceiling` |
| `released-function` | #2870 | `tests/conformance/security/via_to_fn` |
| `via-reentry` | #2880 | `tests/conformance/security/via_itself_as_value` |
| `via_diverges_hides_divergence` | #2890 | `tests/conformance/authority/via_diverges` |
| `checked_reads_secret_constant` | #2892 | `tests/conformance/security/s17_checked_reads_secret_constant` |
| `take_skip_stop` | #2893 | `tests/conformance/types/take_at_skip_and_stop` |
| `report_on_stop_policy` | #2906 | `tests/conformance/security/report_loop_sites`, with `crates/una-cli/tests/report_loop_sites.rs` |
| `for_ever_within_http_secret` | #2989 | `tests/conformance/security/for_ever_within_http_floor` |

One reproducer is not a program the gate's sandbox can judge, and a test of the ordinary test run
equals it: `a13_12_serve_min`, #2904, a request whose target and length are both refused, sent
over the wire, is `crates/una-cli/tests/serve_live.rs` and the server run
`refusals_target_after_framing` of `crates/una-cli/tests/serve_runs.rs`.

## Not in the corpus

- **Open findings, which join with their fix:** #2889 (`policy_nested_to`, `policy_nested_from`),
  #2891 (`d01_systems_dep_under_app_root`), #2894 (`on_stop_starts_diverging_task`), #2903
  (`d03_two_path_needs_one_name`) and #2912. A reproducer of an open finding is not published
  ahead of its fix.
- **Edition 0.2:** `of_raise_late_e0_2`, #2853, whose editions 0.3 and 0.4 twins are above.
- **Not reproduced:** two candidates of the hunt of 2026-12-08 were refused as written, so they
  have no confirmed reproducer: a label inside a `Refined` node of a generic result, and the task
  depth of the `serve` section. The cards filed later on these questions (#2878, #2988, #2991)
  rest on other evidence than these packages.

## How a new confirmed finding joins

A confirmed finding's fix brings its reproducer into the corpus, in the same pull request:

1. If a conformance case of the fix equals the reproducer, as above, add its line to the table of
   equal cases and nothing else.
2. Otherwise copy the reproducer's package here, under `<card>-<what it shows>` (or
   `sa<NNN>-...` for an advisory), in edition 0.3, 0.4 or 0.5, with its `ita.lock`, and nothing a
   run writes (`.una/`, `out/`).
3. Add its row to `cases.json`: the card, the advisory if any, the edition, one sentence of the
   finding, the judge and its arguments, the verdict the fix gives (for a rejection, every error
   with its file, line and column, as `una --json check .` reports it), and the digest,
   `python3 -c "from hunt import corpus; print(corpus.digest('fixtures/corpus/NAME'))"` from
   `scripts/security-hunt`.
4. Add its line to the table of cases above, naming its card.
5. Run `python3 -B -m unittest tests.test_corpus` and, with the fix's `una`, `python3 -B -m hunt
   corpus --una PATH --out DIR`: the case must pass, and its canary, the verdict before the fix,
   must be a finding.

A fix that leaves the reproducer accepted, a finding of a run and not of the check, pins the run's
verdict instead: `run`, with the status `ok` and its output, and a run that ends with U8001 is a
finding. A case is never removed to make the gate pass; a changed verdict is pinned again with its
reason in the pull request that changes it.
