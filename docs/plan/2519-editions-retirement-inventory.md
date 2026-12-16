# Editions 0.1 and 0.2: inventory and dry run (ADR 0140 card 1, #2519)

- Card: #2519, card 1 of 9 of ADR 0140 §9 (`docs/adr/0140-retiring-editions-0-1-and-0-2-before-1-0.md`).
- Date: 2026-12-04.
- Source: `origin/main` at `f23b879ed`; una-bench `origin/main` at `602a36d`; website `origin/main` at `04f167f`; una-by-example `origin/main` at `77af8b34`; vscode-una as checked out (not a Git repository).
- Tool: the `una` built from `f23b879ed` (`cargo build --release -p una-cli`, `una 0.5.4`, development build, z3 5.1.0).
- No file of the language changes in this card. Every move below was made on a scratch copy of the repository, never on `main`.

## 1. Summary

1. **Counts.** On `main` today, 849 packages name edition `0.1` or `0.2` (or name no edition, which is `0.1`) and 691 loose `.una` files default to edition `0.1`, in the areas a test, a gate or a document build reads (§2). `docs/reviews/` holds 970 more manifests and 189 loose files, as history (§5).
2. **Dry run of rule 18** on a scratch copy (§3): edition line, `una fix`, then `una migrate` and the edition `0.5` move as una-by-example did (ube#135). Of the 1,453 conformance cases of editions `0.1`/`0.2`, **1,257 keep every expected output unchanged** in a later edition (498 packages at `0.5`, 145 packages at `0.3`, 452 loose files at `0.5`, 162 loose files at `0.3` in a directory with a manifest), **28 test only a retired behavior** (rule 18: delete with the coverage list), and **168 need a manual change of their expectations**, 142 of them because edition `0.1` reports more information-flow codes than later editions (the defense in depth of `spec/07 §7`), while the program stays rejected (§4.3). Every case of editions `0.3` to `0.5` passes unchanged in both runs except one, `project/toml_syntax_error_defaults`, which pins the fallback edition of an invalid `una.toml` (rule 11, card 5).
3. **`una fix` suffices** for 2 of 3 conformance cases and for 6 of the 7 example packages; `examples/journal` needs one rename (its kind `Entry` is a built-in type from edition `0.2`). Per area in §6.
4. **Rule 23 does not hold today:** four tests and gates read `docs/reviews/` (§5). Card 3 moves those readers, not the evidence.
5. **Rule 20, per area:** a loose conformance file stays loose (edition `0.5` by rule 10) when its expectations hold unchanged at `0.5`, and becomes a directory case of edition `0.3` when they hold only there; the per-area counts are in §4.2.
6. **Gaps in the plan of ADR 0140 §9** that this inventory found (§7): the hunt gate runs its fixed set in editions `0.1` and `0.2`; `scripts/release-gates.sh` checks only the `examples/*/una.toml` packages; the test seal (`hermetic.rs`), the explain examples' default manifest and the guide's default edition (`0.2`) pin the old editions in test code; the conformance runner cannot move a loose file's `const` edits before the switch. Each is placed in a card below.
7. **Cost (§9):** a loose file checks in about 2.4 times the time in edition `0.5` as in `0.1` (20 to 23 ms against 8 to 10 ms, median of 30 runs), the price of the edition `0.5` prelude and standard modules. The conformance suite's wall time did not change measurably (17 to 18 s for 2,572 cases).
8. **Cards 3 to 9** (§10): card 3 splits into three pull requests, card 4 into three; the switch (card 5) carries the 130 loose-file edits that only edition `0.5` reads. **Proposed for R0.5.6** (§11): this card, card 3a (the mechanical moves), card 3c (the readers of `docs/reviews/`, the edition test, the seal) and card 4a (examples, standard library examples, formal generator, evidence, demo, fixtures and the release gate's example loop).

## 2. Inventory: counts per area

"Package" is a directory with a `una.toml` whose `edition` names `0.1` or `0.2`, or names none (edition `0.1`). "Loose" is a `.una` file with no `una.toml` or `ita.una` in its directory or above it in the repository, of edition `0.1` today (`spec/30`, #1175). The file lists are in Appendices B to D; the script is described in Appendix A.

### 2.1 Packages and loose files read by a test, a gate or a document build

| Area | Packages `0.1` | Packages `0.2` | Loose (`0.1`) | Read by |
| --- | --- | --- | --- | --- |
| `tests/conformance/authority` | 9 | 13 | 98 | `conformance` |
| `tests/conformance/fmt` | 1 | 1 | 13 | `conformance` |
| `tests/conformance/names` | 10 | 6 | 33 | `conformance` |
| `tests/conformance/project` | 7 | 3 | 1 | `conformance` |
| `tests/conformance/runtime` | 4 | 41 | 31 | `conformance`, `native` |
| `tests/conformance/security` | 290 | 302 | 250 | `conformance`, `native` |
| `tests/conformance/syntax` | 7 | 13 | 54 | `conformance` |
| `tests/conformance/types` | 7 | 48 | 50 | `conformance` |
| `tests/conformance/verification` | 28 | 21 | 112 | `conformance`, `verification` |
| **`tests/conformance`, all** | **363** | **448** | **642** | |
| `tests/demo` | 4 | | 19 | `demo_scripts`, `scripts/demo/checkpoint-*.sh` |
| `tests/fixtures` | | | 22 | `examples` (the `mistakes/` overlays of the example packages; their edition is the package's, not the loose default) |
| `examples/` | 7 | | | `examples`, `editions`, `verification` gate, `release-gates.sh` |
| `docs/std/examples` | | 16 | | `std_listing` (`prelude/JsonNumber` is #2657) |
| `formal/gen` | | 5 | 8 | the F1 import tests' generators (`formal/gen/*.py`), `editions` |
| `docs/adr/evidence` | | 6 | | none (rule 22: rewritten only if a check runs them; none does) |
| **Total** | **374** | **475** | **691** | |

Against the Context of ADR 0140 (`15d955b04`): `tests/conformance` has one more `0.2` manifest (448) and 6 more loose files (642); `docs/std/examples` has 16 packages of edition `0.2`, not 89, since #2648 and #2654 moved 73 to edition `0.5`.

### 2.2 Documents checked by tests

| Document | What names `0.1`/`0.2` | Read by |
| --- | --- | --- |
| `docs/guide/` (58 pages), `docs/release-notes/` (6), `README.md` | 282 `una` blocks with no `-- edition` line, checked in edition `0.2` (`default_edition` in `guide.rs`; the three guides of `NEWEST_GUIDES` default to `0.5`); 11 blocks with `-- edition 0.1`, 3 with `-- edition 0.2`; 41 pages whose front matter `editions` lists `0.1` or `0.2` | `guide` |
| `crates/una-explain/explain/` (125 texts) | 86 single-file examples, checked under the test seal of edition `0.1`; 17 package examples completed with the test's `MANIFEST` of edition `0.1`; 23 package examples with their own `una.toml` of `0.1` (7) or `0.2` (16) | `explain_examples` |
| `docs/features.json` | 5 features with `edition` `0.1` or `0.2` | `conformance` (`feature_evidence_is_part_of_the_positive_conformance_corpus`), `scripts/site-features.py` |
| `docs/std/listing.json`, `builtins.json` | per-item edition lists (143 lines) | `std_listing` |

### 2.3 Test code and product code

| Where | Count | Card |
| --- | --- | --- |
| `Edition::V0_1`/`V0_2`, `KeywordSet::V0_1`/`V0_2`, `RESERVED_IN_0_2`, `PRELUDE_0_2` in `crates/*/src` | una-check 13 files, una-syntax 5, una-cli 4, una-project 2, una-itaty 1 | 6 |
| the same in `crates/*/tests` | una-check 6 files, una-syntax 4, una-fmt 2, una-cli 1, una-project 1 | 6 |
| string literals `"0.1"`/`"0.2"` and inline manifests in crates | 195 lines in 47 files (an upper bound: some are versions) | 3, 5, 6 |
| the test seal `SEAL` (`crates/una-cli/tests/common/hermetic.rs`): a `una.toml` of edition `0.1` above every single-file fixture | 1 constant, used by 16 test files (28 calls) | 3c, 5 |
| `lexer::lex` and `rewrite::declarations_in` default to `KeywordSet::V0_1`; `runtime.rs` redacts for `Edition::V0_1`; `std_builtins.rs` lists `len` from `V0_1` | 4 places | 6 |
| the standard modules (`crates/una-check/src/std/*.una`, 13 files), parsed in `KeywordSet::V0_2`; the prelude in `V0_1` plus `PRELUDE_0_2` | 13 files | 5 (rule 21) |

### 2.4 Gates and scripts

| Script | What it does with `0.1`/`0.2` | Card |
| --- | --- | --- |
| `scripts/release-gates.sh` (`build_steps_in_order`) | the product checks every `examples/*/una.toml` package at tier 1, and fails when there is none (#2254); the `ita.una` packages of `examples/` are not checked | 4a |
| `scripts/security-hunt` (the `hunt` gate) | `DEFAULT_EDITIONS = ("0.1", "0.2")`, `TWIN_EDITION = "0.2"`, families B and Q in `0.2`/`0.3`, the gate's canaries in `0.2`; 14 files branch on `edition == "0.1"`; the fixed run of 6,888 programs is pinned by digest (`docs/release-gates.md`, "The hunt gate") | 4c (new) |
| `scripts/sanitize.sh` | its canary package is of edition `0.1` | 4a |
| `scripts/demo/checkpoint-1.sh` to `-4.sh` | run `tests/demo` and `examples/` and match texts of edition `0.1` (`[run] grants`, `6 examples: 6 passed`) | 4a |
| `scripts/hosted-x86-64.sh` | two comments on loose cases being edition `0.1` | 7 |
| `docs/reviews/formal-m2-replay/check.sh` (local CI, the `mac` gate) | replays saved dumps of edition `0.1` and `0.2` with `dumpcore.py`; it runs no `una` | none (§5) |
| Gate 1 pin | una-bench `una.lock.json` pins tag `v0.1.9` (`39a160ecfbf6`) of the frozen `release/v0.1`; nothing on `main` reads the pin (the `v0.1.9` strings on `main` are history in `docs/security/advisories.md` and a fixture of `released_sections.rs`) | none (rule 8) |

## 3. The dry run

### 3.1 Method

On a scratch copy of `f23b879ed` (a fresh Git repository, so each step is a commit and every change can be listed), by `dryrun.py` (Appendix A):

1. **Edition `0.3`** (branch `m3`): each `una.toml` of §2.1 names `0.3`; then `una fix --dry-run --tier 0` is read and only its U0103 edits that write `test` are applied (`example` to `test`, ADR 0105), first round only, repeated until none is left (the lesson of ube#135: later rounds carry positions shifted by the first). No other repair of `una fix` is applied, and the file is not formatted, since a conformance case may hold an error on purpose and pins positions. Loose files get the same edit inside a scratch package of edition `0.3`. 50 edits in packages, 127 in loose files.
2. **Edition `0.5`** (branch `m5`, from step 1): `una migrate` on every package (with `--name`, for 196 cases whose directory name holds `__`, which is not a package name), the `edition` line of `ita.una` to `0.5`, `una ita lock`, then `una fix`'s U7007 edits that write `const` or `var` (`let`, ADR 0137), as above. 1,597 edits in packages, 747 in loose files. `una migrate` refused 4 packages, each a case whose manifest is wrong on purpose (`authority/empty_grants`, `project/lock_encoding`, `project/unknown_manifest_key`, `tests/demo/checkpoint-2/bad_manifest`); they stay at `0.3`. `una migrate` also wraps lines over 100 columns in 100 source files (canonical form of edition `0.4`), which moves positions.
3. **The default.** In the scratch copy only, `Edition`'s `#[default]` was moved to `V0_3` (step 1) or `V0_5` (step 2), and the test seal of `hermetic.rs` was made a `una.toml` of `0.3` or an `ita.una` of `0.5`, so that a loose case is checked as rule 10 (or, in step 1, a manifest of `0.3`) would check it.
4. **The suites**, built from the scratch copy (`cargo test --release -p una-cli`): `conformance` in both steps; `std_listing`, `examples`, `demo_scripts`, `explain_examples` and `editions` in step 2. Every other package and loose file of §2.1 was checked with `una check --tier 1` before, at `0.3` and at `0.5` (Appendix C).

The `native` suite (which also runs the programs of `docs/reviews/`) and `guide` were not run in the dry run: `native` needs the native toolchain per program and is a release gate; `guide`'s blocks are not moved by this dry run (§6.6).

### 3.2 Results of the conformance suite

| Run | Cases | Pass | Fail | Wall time |
| --- | --- | --- | --- | --- |
| `main` as is | 2,572 | 2,572 | 0 | 23.9 s |
| step 1, edition `0.3` | 2,572 | 2,374 | 198 | 17.7 s |
| step 2, edition `0.5` | 2,572 | 2,067 | 505 | 18.4 s |

(Load average 12 to 18 from other work; the times are not a comparison.) Every failure is a case of §2.1, except `project/toml_syntax_error_defaults`, a case of edition `0.3` whose `una.toml` is not TOML, so it pins the fallback edition (today `0.1`; rule 11 makes it `0.3`): card 5 changes its expectations with the fallback.

## 4. The conformance suite, case by case

### 4.1 The proposed move of each case

A case moves to the newest edition at which every expectation holds unchanged, so that card 3 changes no expected output; the others are listed for a decision.

| Move | Packages | Loose | What card 3 does |
| --- | --- | --- | --- |
| `0.5`: unchanged at `0.5` | 498 | | `una migrate`, `edition 0.5`, `una ita lock`, `una fix` U7007 |
| `0.3`: unchanged at `0.3` only | 145 | | edition line, `una fix` U0103 |
| loose, `0.5`, as is | | 322 | nothing: the file is the same and holds in `0.1` and `0.5` |
| loose, `0.5`, `una fix` | | 130 | the `const`/`var`/`test` edits, which only edition `0.5` reads: they land with the switch (card 5), by the same script, since no manifest can carry them earlier without leaving loose |
| `dir 0.3`: unchanged only in a directory of `0.3` | | 162 | becomes a directory case `<name>/una.toml` (`0.3`) with `src/<name>.una` and `verification.lock`; its `-- expect` positions gain the file `src/<name>.una:` and keep line and column |
| retire (rule 18) | 27 | 1 | delete, with the coverage list of §4.3 |
| manual | 141 | 27 | §4.3 |
| **Total** | **811** | **642** | |

### 4.2 How the loose files move, per area (rule 20)

| Area | Loose | Stay loose (`0.5`) | Of which need `una fix` at the switch | Become `0.3` directories | Manual or retired | Choice |
| --- | --- | --- | --- | --- | --- | --- |
| authority | 98 | 75 | 23 | 17 | 6 | stay loose; the 17 as directories |
| fmt | 13 | 13 | 1 | 0 | 0 | stay loose |
| names | 33 | 27 | 4 | 4 | 2 | stay loose; the 4 as directories |
| project | 1 | 1 | 0 | 0 | 0 | stay loose |
| runtime | 31 | 27 | 23 | 4 | 0 | stay loose; the 4 as directories |
| security | 250 | 165 | 50 | 71 | 14 | stay loose; the 71 as directories |
| syntax | 54 | 50 | 4 | 4 | 0 | stay loose; the 4 as directories |
| types | 50 | 42 | 8 | 3 | 5 | stay loose; the 3 as directories |
| verification | 112 | 52 | 17 | 59 | 1 | stay loose; the 59 as directories |
| **All** | **642** | **452** | **130** | **162** | **28** | |

Why: in every area most loose files hold unchanged at `0.5`, so keeping them loose is the smallest change of expected outputs and follows rule 10, which the Owner chose for a newcomer's file. The 162 that differ at `0.5` differ for two reasons that change positions, not meaning: `let` written `const` (5 more columns before a diagnostic on the same line: 120 cases of all kinds are "positions only" at `0.5`) and the canonical form of edition `0.4` and later, which reports a line over 100 columns as U7001 (113 loose files, 53 of them in `verification` and 54 in `security`, whose cases have long `requires` lines). Moving them into a directory of `0.3` keeps every line and column; updating their positions at `0.5` instead would revisit their 426 `-- expect: error` lines, after a `una fmt` that moves lines as well as columns. The alternative, one directory with a manifest per area holding all its loose files, would make the area one package (`compiler/testing.md §2`, discovery), so it is not available without a change to the runner.

### 4.3 Retired and manual cases

**Retired (28; rule 18):** cases whose name and `-- test` line say they test edition `0.1` or `0.2` behavior that no later edition has: `authority/contracts_edition_0_1`, `contracts_edition_0_2`, `dead_attempt_edition_0_2`, `dead_clause_edition_0_2`, `narrowed_rebinding_edition_0_2`, `op_condition_edition_0_2`; `names/builtin_type_names_0_1`, `import_std_host_http_0_1.una`, `map_names_0_1`, `test_name_0_2`, `text_names_0_1`; `project/boundaries_edition_0_2`, `profile_edition_0_2`; `syntax/constraint_in_0_1`, `effect_clauses_in_0_1`, `for_loop_in_0_1`, `gives_in_0_1`, `memory_words_in_0_1`, `together_in_0_1`; `types/effect_polymorphism_in_0_1`, `float_literal_edition_0_1`, `float_literal_edition_0_2`, `float_names_edition_0_2`, `float_to_f64_edition_0_2`, `recursive_kinds_in_0_1`, `units_edition_0_2`; `verification/refined_elements_0_2`, `refined_elements_0_2_facts`. Coverage: each is an edition gate (U0101, U0103, U7002, U1001 for a name an older edition lacks, U1002 for a name a later edition takes) or an older rule; the later edition's rule is pinned by the cases of editions `0.3` to `0.5` that the same issue added. Card 3 lists, per deleted case, the case that keeps its rule, or "gone with the edition".

**Manual (168):**

- **142 cases of `security/` (133 packages of edition `0.1`, 9 loose files) that lose an information-flow code at `0.3`**, mostly the `hof_*` matrix of #346/#350, the 17 cases of T-App named `*_0_1` (`decided_argument_to_*_0_1`, `tapp_*_0_1`, which have no edition `0.2` twin by name, so they are kept, not retired) and `generic_*`: edition `0.1` adds U4002/U4003 (defense in depth, `spec/07 §7`, "Edition 0.1: decisions given to functions") where editions `0.2` and later reject the same program at the function argument (U4001) or accept it by result summaries (ADR 0067). In 128 of them the program is still rejected at `0.3`; the expectations shrink to the `0.3` codes, or the case is deleted where its `0.2` twin already pins the rule.
- **14 of those, and 4 others, are accepted at `0.3`** (Appendix B, `-U400x` with no code left): `authority/inferred_into_map.una`, `authority/lambda_into_pure_param.una`, `security/gate1_list_shapes.una`, `security/hof_function_value__decided_argument`, `security/hof_boundary__effect__unrelated_annotated`, `security/hof_rule_350__effect__two_params_unused`, `security/hof_annotated_nested__result__prelude_returned` and nine `__control` cases; `types/refined_type_argument.una`, `types/sweep_refined_type_argument.una`. Checked one by one at `0.1`, `0.2` and `0.3`: every one is rejected only by edition `0.1` and accepted by edition `0.2` (or, for the two refined type arguments and `verification/refined_elements_0_2_facts`, by `0.3`), so `0.3` accepting it is shipped, stable behavior of edition `0.2`, not a change of this plan. Correction (2026-12-07, #2793): `security/hof_annotated_nested__result__prelude_returned` is not such a case. Edition `0.2` accepted it because of a defect, not by design: a flow into a generic call's function result used directly, without binding it first, was checked before the call's type variables had their final labels, and a labeled value reached a lower reader (#2793). With that fixed, every edition rejects it (from edition `0.2`, U4001 at the lambda's annotated parameter), so it does not stay as a positive case of `0.3`; its `__control` stays accepted. Likewise `security/gate1_list_shapes.una` (2026-12-08, #2793): its generic list helpers fold from `[]` with an unannotated accumulator, which every edition now refuses (U4001 at the accumulator and at the inner step's parameter), so it is a rejected case, not a positive case of `0.3`. Since #3101 (2026-12-14), the read rule of `spec/07 §7` rule 2, in edition `0.3` and later, accepts those helpers again, since their steps read no label of the accumulator's element type before it rises, so `security/gate1_list_shapes.una` is again a positive case of `0.3`; editions `0.1` and `0.2` keep the bind-time rule, which `security/gate1_list_shapes_0_1` and `_0_2` pin. They stay as positive cases of `0.3` (`-- expect: ok`), or are deleted where a `0.2` twin exists. Since this touches the information-flow corpus, card 3b names them to the review by area at release validation.
- **26 others:** `security/generic_result_summary_leaks_0_1` (a binding named `test`, a rename); a code that a later rule adds or removes (`authority/inferred_fails_into_map.una` +U3007, `second_class_after_pure_argument.una` +U2025, `sweep_authority_fn_variance.una`, `inferred_fn_value_into_map.una`, `runtime/fails_of_relay` +U3026, `security/fold_append_leaks.una` +U2026, `generic_hof.una` and `generic_result_summary_leaks` +U0101 (a binding named `test`), `hof_annotated_nested__failure__if_fail__control` +U3025, `hof_prelude_named__failure` +U3013, `sweep_variance_generic_body.una` +U3006, `syntax/gives_before_0_3` (U4007 in place of U0103), `types/fixed_width_edition_01.una`, `generic_sum_refinement` and `refinement_type_arguments.una` +U5001 (edition `0.3` keeps a refinement that `0.1` erased, so the obligation is refuted)), and 7 cases whose `test` edit moves a pinned position (`names/duplicate_example.una`, `security/filter_len.una`, `structural_prelude_leaks.una`, `types/recursive_kind.una`, `verification/fn_type_refinement_erased`, `sweep_flow_let_generic.una`). Each is a one-case edit of its expectations, or a rename.

### 4.4 The edition test

`crates/una-cli/tests/editions.rs` fails in step 2 in three tests: `every_edition_0_2_package_checks_the_same_in_edition_0_3` (no `0.2` package left, so its control fails: card 3c retires the `0.2`-to-`0.3` test with edition `0.2`, rule 20), `every_edition_0_3_package_checks_the_same_in_edition_0_4` (`una migrate` refuses `authority/empty_grants`, a `0.3` case wrong on purpose: the `0.3` test must skip the 4 manifest-error cases or list them), and `every_expected_difference_is_exact` (reads a `una.toml` that `una migrate` replaced). Card 3c rewrites the test to start at `0.3` against `0.4` (rule 20, ADR 0121's amendment), and its corpus grows by the 145 packages and 162 directories moved to `0.3`.

## 5. Rule 23: what reads `docs/reviews/`

Rule 23 assumes that no test or gate reads `docs/reviews/`. Four do:

| Reader | What it reads | Runs `una`? | Proposal (card 3c) |
| --- | --- | --- | --- |
| `crates/una-cli/tests/common/case_lists.rs` (`native_programs`), through `crates/una-test-cases/build.rs` (which also watches `docs/reviews`) and `crates/una-cli/tests/native.rs` | every program with `pub main(` under `docs/reviews/*/adversarial/` and `docs/reviews/*/*/adversarial/`: 77 programs (41 packages of `0.1`, 31 loose files, 5 nested) | yes: interpreter against native code | drop the `docs/reviews` leg of `native_programs`; the conformance cases that the adversarial reviews added already pin each finding, and a program that has no such case is copied, moved by rule 18, to `tests/native/` |
| `crates/una-cli/tests/verification.rs` (4 tests of ADR 0064, `a_forged_or_foreign_cache_entry_is_solved_again` and its siblings) | the package `docs/reviews/v0.1-review/adversarial/escape-proof-cache-forgery` (edition `0.1`) | yes | copy the package to `tests/fixtures/proof-cache-forgery/`, moved to `0.3` (`una fix` suffices: it holds no `example`) |
| `scripts/local-ci.sh` (step "Formal replay"), so the `mac` and `linux` gates | `docs/reviews/formal-m2-replay/check.sh`, which runs the Lean checker on saved Core dumps of editions `0.1` and `0.2` | no | none: it reads saved documents and runs no `una`, so the switch does not touch it |
| `scripts/security-hunt/hunt/gate.py` (`REPLAY`) | `docs/reviews/formal-m2-replay/core-s27`, saved Core documents | no | none, for the same reason |

`scripts/gate-tier.sh` and its self-test name `docs/reviews/*/adversarial` only to classify a changed path (an adversarial program is lane `full`); that stays right after the move, and is updated with it.

## 6. The other areas, item by item

Appendix C has every item with its codes before, at `0.3` and at `0.5`.

### 6.1 `examples/` (7 packages, rule 19)

| Package | Target | `una fix` suffices? | Changes beyond it |
| --- | --- | --- | --- |
| events | `0.5` | yes (6 U7007 edits) | `una migrate` rewraps one long `given` line |
| greenhouse | `0.5` | yes (7) | |
| hello | `0.5` | yes (0) | |
| journal | `0.5` | no | rename `kind Entry` (a built-in type of maps from edition `0.2`, U1002) and its uses; then 4 U7007 edits |
| pantry | `0.5` | yes (4) | rewrapped lines |
| shortlinks | `0.5` | yes (8) | rewrapped lines |
| toolshelf | `0.5` | yes (6) | rewrapped lines |

Each checks clean at tier 1 at `0.5` (journal after the rename). Beyond the packages: `examples.rs`'s `the_examples_contain_every_construct_of_the_charter_scope` lists the construct `examples`, which no package has once `example` is `test`, so the construct list follows (card 4a); the `mistakes/` overlays of `tests/fixtures/examples/` move with their package (in step 2, those of pantry, shortlinks and toolshelf report U7001 at `0.5`: they are formatted with their package); the READMEs' `sh` blocks; the `verification` gate's list; and `scripts/release-gates.sh`, whose loop `for manifest in examples/*/una.toml` would find no package and fail (#2254) once the 7 move: it must check every `examples/*` package with `una.toml` or `ita.una`.

### 6.2 `docs/std/examples` (16 packages of `0.2`)

Target `0.5`. `una check` is clean at `0.5` for 15; `prelude/HttpError` needs two `when` arms (`Interrupted`, `RateLimited`: edition `0.5`'s `HttpError` has more variants, U2007). `std_listing`'s `each_example_of_the_reference_checks_prints_its_output_and_needs_its_item` accepts a newest-edition example only with the exact `ita.una`/`ita.lock` it writes (a blank line after `edition`, no `escapes`), so each moved example takes that form, and `prelude/JsonNumber` (`checked`) waits for #2657. Separately, `std_listing`'s `each_builtin_signature_checks_in_exactly_its_editions_and_a_wrong_call_does_not` reads its lock from the conformance case `types/map_methods/verification.lock`, which `una migrate` removes: card 4a reads the repository's `verification.lock` instead.

### 6.3 `formal/gen` (5 packages of `0.2`, 8 loose files)

The loose files are the modules of edition `0.2` packages that the generators' docstrings describe, and `loop_import_tests.una` is of `0.4`. Every one gives the same codes at `0.2`, `0.3` and `0.5` (Appendix C), and `una fix` suffices (U7007 at `0.5`, 1 edit per `hmac_import_tests` package). The exports carry spans (the manifest's last line plus one) and an `edition` field, so moving a package regenerates its `formal/UnaFormal/F1/*ImportTests.lean`, and the formal gate rebuilds them: target `0.3` (one line in each docstring, the export's span unchanged) unless the formal track prefers `0.5`; card 4a.

### 6.4 `docs/adr/evidence` (6 packages of `0.2`)

No test or gate checks them. Rule 22 rewrites them only if a check runs them: leave them as written, as evidence of ADRs 0106 and 0107. (At `0.5` they check clean with 2 to 3 U7007 edits each.)

### 6.5 `tests/demo` (4 packages, 19 loose files)

Same codes at `0.1`, `0.3` and `0.5` for every item (Appendix C). The demo scripts are the work: `scripts/demo/checkpoint-3.sh` fails in step 2 on texts of edition `0.1` (`[run] grants` in U3012's message, `6 examples: 6 passed`, the run output of `countdown.una` and `gate.una`). Card 4a moves the packages to `0.5` and rewrites the scripts' expected texts.

### 6.6 Documents checked by tests (rule 22)

- **The guide:** 282 blocks default to edition `0.2` in `guide.rs`, and 14 name `0.1` or `0.2`. They do not depend on the loose default, but `guide.rs` writes `una.toml` with edition `0.2` for them, which the switch makes U7002 (rule 13). So they move before card 5, not with card 7: `default_edition` returns `0.5` for every page, each block is moved like a loose file (`una fix` U7007, canonical form), and a block that shows an older edition on purpose keeps its `-- edition` line and moves to `0.3` (the `edition` page and its migration section are rewritten by card 5). #2648 and #2654 already moved the three newest guides.
- **The explain texts:** the 86 single-file examples pass at `0.5` unchanged (`explain_examples` passed in step 2 under the `0.5` seal), thanks to #2654. The 17 package examples completed with the test's `MANIFEST` of `0.1`, and the 23 with their own `una.toml` of `0.1`/`0.2`, move to `0.3` or `0.5` before the switch; `MANIFEST` follows.
- **`docs/features.json`:** 5 features name `0.1`/`0.2` and pin the edition of their evidence case; they follow the cases (card 3a).

## 7. Gaps in ADR 0140 §9 that this inventory adds to the cards

1. **The hunt gate** (`scripts/security-hunt`, `docs/release-gates.md` "The hunt gate") runs its fixed, digest-pinned set in editions `0.1` and `0.2`, with an edition `0.3` sample. After the switch a program of `0.1` or `0.2` gets U7002, so the gate fails. Card 4c (new) moves `DEFAULT_EDITIONS` to `("0.3", "0.4")` or `("0.3", "0.5")`, the canaries and `TWIN_EDITION` with it, regenerates and re-pins the digests, re-measures the time budgets, and keeps every operator's forms reachable (the sample's unit tests). It is a gate change and gets the review by area at release validation; it changes no check of the compiler.
2. **The release gates' example check** (§6.1): one loop of `scripts/release-gates.sh`, card 4a.
3. **Test code that pins the old editions:** the seal of `hermetic.rs` (a `una.toml` of `0.1`), `explain_examples.rs`'s `MANIFEST`, `guide.rs`'s `default_edition` (`0.2`), `std_listing.rs`'s lock path, `examples.rs`'s construct list, and `docs/features.json`. The seal must say what rule 10 says, an edition `0.5` default for a loose file, or the tests check single files in an edition no user gets: card 5 changes it together with the default (it cannot be earlier, since a seal of `0.5` before the switch makes the 130 loose files of §4.1 change edition under the product's own default of `0.1`).
4. **The 130 loose files that need `const`** can only change with the switch (§4.1): card 5 carries them, generated by the script of Appendix A and checked by the suite in the same pull request.
5. **una-by-example and the website are not only "70 manifests"** (§8).

## 8. Outside this repository

| Repository | What names `0.1`/`0.2` | Plan |
| --- | --- | --- |
| una-bench (`602a36d`) | `una.lock.json` pins tag `v0.1.9`; 98 manifests of `0.1` (tasks 80, feasibility 7, suite-d 7, codebases 4); 486 `.una` files of tasks and codebases with no manifest of their own (the harness assembles them into the scaffolds); the primer (`primers/una-primer.md`, 24 lines) and `docs/preregistration.md` (31) | not migrated (rule 9). Card 9 (optional) adds one line. |
| una-by-example (`77af8b34`) | chapter 19 (`19-editions`) keeps 4 packages of `0.1`, 10 of `0.2` and 1 that names none on purpose, and 11 overlay files over them, to teach what an edition gates (#2526, comment of the website session); its README names the editions 112 times. Every other chapter is on `0.5` since ube#112. | card 8, by the plan of #2526: chapter 19's packages of `0.1`/`0.2` become described examples, their expected outputs pinned to the last release that serves them. |
| website (`04f167f`) | `vendor/una-by-example` (the copy above: 4 + 10 + 1 manifests), `vendor/una-docs` (7 manifests of `0.1`, 89 of `0.2`, 194 documents naming them: a vendored copy of `docs/`, older than #2648), `learn-pages.json`, `scripts/preview/editions.mjs` and its test, `docs/site-map.md` | card 8: the copies follow their sources after the release that ships card 5; the Learn pages on editions change. |
| vscode-una (not a Git repository) | `syntaxes/una.tmLanguage.json` (the group commented "Memory model (edition 0.2)"), `test/suite.js` (a `una` serving only `0.1`), `CHANGELOG.md` (2 lines, history) | card 8: the comment, and the test's older `una`; the grammar group stays, since editions `0.3` to `0.5` still lex those words (rule 24). |

## 9. Costs: one loose file in edition `0.1` and in edition `0.5`

`una check` of one loose file, under a manifest of edition `0.1` and under an `ita.una` of edition `0.5` (the file moved by `una fix`), by the `una` of `f23b879ed` (release build), 31 runs each, interleaved, the first dropped, on an Apple M1 Max at a load average of 16 to 18 from other work (2026-12-04):

| File | Tier | Edition `0.1` (median, min) | Edition `0.5` (median, min) | Ratio |
| --- | --- | --- | --- | --- |
| `tests/demo/checkpoint-4/bands_fixed.una` (10 lines, one proof) | 1 | 10 ms, 8 ms | 23 ms, 20 ms | 2.4 |
| the same | 0 | 9 ms, 7 ms | 22 ms, 19 ms | 2.5 |
| `tests/conformance/types/types_tour.una` (85 lines) | 0 | 8 ms, 7 ms | 20 ms, 19 ms | 2.6 |

The difference, about 12 ms per check, is constant in the file's size: it is the prelude and the standard modules of edition `0.5` (collections, the numeric foundation), parsed and checked for every package. Tier 1 adds nothing measurable here because the proof is cached. For the conformance suite, which checks 452 loose files at `0.5` after the move, that is about 5 CPU seconds spread over the cores; its wall time did not change measurably (§3.2). No complexity changes (ADR 0140 § Costs): the extra work is O(size of the standard modules) per check, as for every package of edition `0.5` today.

## 10. Cards 3 to 9: order and size

Sizes: S (under a day, under 50 files), M (one to two days, or hundreds of mechanical file changes), L (more). Each is one pull request unless split here.

| Order | Card | Scope | Size | Depends on |
| --- | --- | --- | --- | --- |
| 1 | **3a** Conformance, mechanical | the 498 packages to `0.5` and the 145 to `0.3` (§4.1), the 162 loose files to directories of `0.3`, the 28 retired cases with their coverage list, `docs/features.json`; every expected output of every case unchanged, by the script of Appendix A | L in files (about 2,000), S in judgment | card 2 |
| 2 | **3c** Readers and edition test | §5's readers of `docs/reviews/` (`case_lists.rs`, `una-test-cases/build.rs`, `verification.rs`'s fixture, `gate-tier.sh`); `editions.rs` from `0.3` against `0.4`; `std_listing.rs`'s lock path | M | 3a |
| 3 | **3b** Conformance, manual | the 168 cases of §4.3, each with its decision (shrink to the `0.3` codes, delete for a `0.2` twin, rename); the 18 accepted cases named to the review by area | M | 3a |
| 4 | **4a** Examples and the rest | `examples/` (journal's rename), `tests/fixtures` overlays, `docs/std/examples` (but `JsonNumber`, #2657), `formal/gen` and its Lean files, `tests/demo` and `scripts/demo/*`, `scripts/release-gates.sh`'s loop, `scripts/sanitize.sh`'s canary, `examples.rs`'s construct list | M | 3a |
| 5 | **4b** Checked documents | the guide's 296 blocks (`default_edition` to `0.5`), the release notes' and README's blocks, the 40 explain package examples and `MANIFEST` | M | none |
| 6 | **4c** The hunt gate | §7.1 | M to L | none; a release candidate run after it |
| 7 | **5** The switch | as ADR 0140 §9, plus the 130 loose-file edits of §4.1, the test seal (§7.3), `project/toml_syntax_error_defaults` | M | 3a, 3b, 3c, 4a, 4b, 4c |
| 8 | **6** Remove the code | as ADR 0140 §9, plus §2.3's `lex`/`declarations_in` defaults and the runtime's `V0_1` redaction | M | 5 |
| 9 | **7** Guide and specification prose | as ADR 0140 §9 (the prose; the blocks went with 4b); `scripts/hosted-x86-64.sh`'s comments | M | 5 (may land with it) |
| 10 | **8** Website, una-by-example, vscode-una | as ADR 0140 §9 and #2526 | M, other repositories | the release that ships 5 |
| 11 | **9** una-bench | one line, optional | S | the release that ships 5 |

None of these changes a check that edition `0.3` or later applies. Card 3b deletes or reduces expectations of information-flow cases of edition `0.1`; its list of the 18 programs that edition `0.2` already accepts is the input of the review by area.

## 11. Proposal for R0.5.6 (`v0.5.6`)

R0.5.6 is one week (from the `v0.5.5` tag). Proposed, in this order: **card 1** (this inventory, merged after the `v0.5.5` tag), **card 3a**, **card 3c** and **card 4a**. They are mechanical or test-only, change no expected output of edition `0.3` to `0.5`, and leave `main` serving all five editions, so `v0.5.6` ships no user-visible change of editions. Cards 3b, 4b and 4c go to R0.5.7 with the switch (card 5) at its end if they are done, else to R0.5.8; card 6 follows in the release after the switch, and cards 8 and 9 after the release that ships the switch, by the handoff to the website session.

## Appendix A. How the inventory and the dry run were made

The scripts are scratch tools of this card and are not added to the repository; their logic, for a rerun:

- **Inventory:** for each repository and commit, `git ls-tree -r` and `git cat-file --batch` (never the working copy). A `una.toml` is a package of `0.1`/`0.2` when its first `edition = "..."` line names it or when it has none. A `.una` file is loose when no directory from its own up to the repository root holds `una.toml` or `ita.una`. A document "names" the editions in a line matching `edition = "0.1"`, `edition 0.2`, `` `0.1` ``, `"0.2"` or `-- edition 0.1`.
- **Dry run:** a scratch copy (`git archive f23b879ed`), each step a commit. `una --json fix --dry-run --tier 0 <package or file>`; of `applied`, the edits of round 1 with code U0103 and replacement `test`/`tests` (step 1) or U7007 and replacement `const`/`var` (step 2) are applied, last first, by line and column in Unicode scalars, until none is left. A loose file is fixed inside a scratch package of the target edition and copied back. `una migrate` (with `--name` with `__` folded to `_` when the directory is not a package name), the `edition` line of `ita.una` to `0.5`, `una ita lock`. Then, in the scratch copy only, `Edition`'s `#[default]` and the test seal set to the target edition, and `cargo test --release -p una-cli --test conformance` (and the suites of §3.1). A failure of the runner is classified from its message: `missing error`, `implemented codes it does not expect`, output, or a directive that no longer applies.
- **Cost:** `una check --tier N <file>` under a manifest of each edition, interleaved, timed by `time.perf_counter`.

## Appendix B. The conformance cases, case by case

One line per case of `tests/conformance` that names or defaults to edition `0.1` or `0.2` (811 packages, 642 loose files). Columns: the case (relative to `tests/conformance/`; a name ending in `.una` is a loose file), its edition today (`d` = loose, edition `0.1` by default), the result at edition `0.3` (edition line, then `una fix` U0103 `example` to `test`), the result at edition `0.5` (then `una migrate`, edition `0.5`, `una ita lock`, `una fix` U7007 `let` to `const`/`var`; a loose file under the default of rule 10), and the proposed move (§4): `loose, 0.5, as is` needs no edit; `loose, 0.5, una fix` needs the `una fix` edits, which only edition `0.5` reads, so they land with the switch (card 5); `dir 0.3` becomes a directory case of edition `0.3`; `0.5` and `0.3` are the package's target; `retire` and `manual` are listed in §4.3. `ok` means every expectation of the case holds unchanged; `pos` that the same codes are reported at moved positions; `-Uxxxx` an expected code no longer reported; `+Uxxxx` a code reported and not expected; `out` a run or test output that differs; `dir` a directive that no longer applies (a position past the end of a reformatted line, or a `una.toml` that `una migrate` replaced).

```text
authority/alias_authority_ops_alias.una                                  d   ok                     pos                        dir 0.3
authority/alias_authority_ops_inline.una                                 d   ok                     pos                        dir 0.3
authority/alias_authority_with_alias.una                                 d   ok                     ok                         loose, 0.5, as is
authority/alias_authority_with_inline.una                                d   ok                     ok                         loose, 0.5, as is
authority/attempt_relay                                                  0.2 ok                     pos                        0.3
authority/attenuated_binding_repair.una                                  d   ok                     ok                         loose, 0.5, as is
authority/attenuated_binding_repair_call.una                             d   ok                     pos                        dir 0.3
authority/authority_tour.una                                             d   ok                     ok                         loose, 0.5, una fix
authority/callee_needs_capability.una                                    d   ok                     ok                         loose, 0.5, as is
authority/callee_needs_operations.una                                    d   ok                     ok                         loose, 0.5, as is
authority/cap_as_value.una                                               d   ok                     pos                        dir 0.3
authority/cap_bound_twice.una                                            d   ok                     ok                         loose, 0.5, as is
authority/cap_compared.una                                               d   ok                     ok                         loose, 0.5, as is
authority/cap_in_pure_function.una                                       d   ok                     ok                         loose, 0.5, as is
authority/cap_in_record.una                                              d   ok                     ok                         loose, 0.5, as is
authority/cap_interpolated.una                                           d   ok                     ok                         loose, 0.5, as is
authority/cap_not_in_scope.una                                           d   ok                     ok                         loose, 0.5, as is
authority/cap_reference_ok.una                                           d   ok                     ok                         loose, 0.5, as is
authority/checked_in_lambda_counts.una                                   d   ok                     pos                        dir 0.3
authority/checked_within_budget                                          0.1 ok                     ok                         0.5
authority/contracts_edition_0_1                                          0.1 +U3023                 dir                        retire
authority/contracts_edition_0_2                                          0.2 -U7002                 dir                        retire
authority/contracts_edition_0_2_erased                                   0.2 ok                     ok                         0.5
authority/dead_attempt_edition_0_2                                       0.2 +U3026                 +U3026                     retire
authority/dead_clause_edition_0_2                                        0.2 +U3025                 +U3025                     retire
authority/effect_in_attempt_arg.una                                      d   ok                     ok                         loose, 0.5, as is
authority/effect_in_checked.una                                          d   ok                     ok                         loose, 0.5, as is
authority/effect_in_expect.una                                           d   ok                     ok                         loose, 0.5, una fix
authority/effect_in_if_condition.una                                     d   ok                     ok                         loose, 0.5, as is
authority/effect_in_interpolation.una                                    d   ok                     ok                         loose, 0.5, as is
authority/effect_in_lambda_arg.una                                       d   ok                     ok                         loose, 0.5, as is
authority/effect_in_opaque_predicate.una                                 d   ok                     ok                         loose, 0.5, as is
authority/effect_in_predicate_line.una                                   d   ok                     ok                         loose, 0.5, una fix
authority/effect_in_requires.una                                         d   ok                     ok                         loose, 0.5, as is
authority/effect_in_when_scrutinee.una                                   d   ok                     ok                         loose, 0.5, as is
authority/effect_in_with_arg.una                                         d   ok                     ok                         loose, 0.5, as is
authority/effectful_lambda_escapes.una                                   d   ok                     pos                        dir 0.3
authority/effects_exceed_uses.una                                        d   ok                     ok                         loose, 0.5, as is
authority/empty_grants                                                   0.1 ok                     ok                         0.5
authority/escape_budget_exceeded                                         0.1 ok                     ok                         0.5
authority/escape_failure.una                                             d   ok                     pos                        dir 0.3
authority/escape_through_generic.una                                     d   ok                     ok                         loose, 0.5, una fix
authority/escape_to_pure.una                                             d   ok                     pos                        dir 0.3
authority/example_handler_host_capability.una                            d   ok                     ok                         loose, 0.5, una fix
authority/examples_with_given.una                                        d   ok                     ok                         loose, 0.5, una fix
authority/fail_outside_kind.una                                          d   ok                     ok                         loose, 0.5, as is
authority/fail_without_fails.una                                         d   ok                     ok                         loose, 0.5, as is
authority/fallible_in_handling_clause.una                                d   ok                     ok                         loose, 0.5, una fix
authority/fn_param_without_uses.una                                      d   ok                     ok                         loose, 0.5, as is
authority/function_type_components.una                                   d   ok                     ok                         loose, 0.5, una fix
authority/function_value_escapes.una                                     d   ok                     pos                        dir 0.3
authority/given_missing.una                                              d   ok                     ok                         loose, 0.5, una fix
authority/given_order.una                                                d   ok                     ok                         loose, 0.5, una fix
authority/granted_host_capability                                        0.1 ok                     ok                         0.5
authority/handler_all_ops_ok.una                                         d   ok                     ok                         loose, 0.5, as is
authority/handler_ensures_violated.una                                   d   ok                     ok                         loose, 0.5, as is
authority/handler_extra_op.una                                           d   ok                     ok                         loose, 0.5, as is
authority/handler_missing_op.una                                         d   ok                     ok                         loose, 0.5, as is
authority/handler_op_param_count.una                                     d   ok                     ok                         loose, 0.5, as is
authority/handler_uses_not_held.una                                      d   ok                     ok                         loose, 0.5, as is
authority/handler_wrong_capability.una                                   d   ok                     ok                         loose, 0.5, as is
authority/handler_wrong_fails.una                                        d   ok                     ok                         loose, 0.5, as is
authority/host_capability_in_example.una                                 d   ok                     ok                         loose, 0.5, una fix
authority/host_in_given_arg.una                                          d   ok                     +U4001                     dir 0.3
authority/inferred_capability_conflict.una                               d   ok                     ok                         loose, 0.5, as is
authority/inferred_fails_callee_declared_after.una                       d   ok                     ok                         loose, 0.5, una fix
authority/inferred_fails_callee_declared_before.una                      d   ok                     ok                         loose, 0.5, una fix
authority/inferred_fails_fail_then_pass.una                              d   ok                     ok                         loose, 0.5, una fix
authority/inferred_fails_first_fail.una                                  d   ok                     ok                         loose, 0.5, as is
authority/inferred_fails_group.una                                       d   ok                     ok                         loose, 0.5, una fix
authority/inferred_fails_group_waiter.una                                d   ok                     ok                         loose, 0.5, una fix
authority/inferred_fails_into_map.una                                    d   +U3007                 +U3007                     manual
authority/inferred_fails_pass_then_fail.una                              d   ok                     ok                         loose, 0.5, una fix
authority/inferred_fn_value_into_map.una                                 d   -U3003                 -U3003                     manual
authority/inferred_headers.una                                           d   ok                     ok                         loose, 0.5, una fix
authority/inferred_into_map.una                                          d   -U3001                 -U3001                     manual
authority/inferred_op_exceeds_header.una                                 d   ok                     ok                         loose, 0.5, as is
authority/inferred_pub_no_uses.una                                       d   ok                     ok                         loose, 0.5, as is
authority/lambda_in_generic_box.una                                      d   ok                     ok                         loose, 0.5, as is
authority/lambda_in_list.una                                             d   ok                     pos                        dir 0.3
authority/lambda_in_option.una                                           d   ok                     ok                         loose, 0.5, as is
authority/lambda_into_pure_param.una                                     d   -U3004                 -U3004                     manual
authority/lambda_returned.una                                            d   ok                     ok                         loose, 0.5, as is
authority/module_capability_shadows_host.una                             d   ok                     ok                         loose, 0.5, una fix
authority/narrowed_rebinding_edition_0_2                                 0.2 -U0101                 -U0101                     retire
authority/narrowed_rebinding_edition_0_2_erased                          0.2 ok                     ok                         0.5
authority/narrowing_repairs_edition_0_2                                  0.2 ok                     ok                         0.5
authority/nested_effect.una                                              d   ok                     ok                         loose, 0.5, as is
authority/no_grants_listed                                               0.1 ok                     ok                         0.5
authority/no_run_table                                                   0.1 ok                     ok                         0.5
authority/op_condition_edition_0_2                                       0.2 -U0101                 -U0101                     retire
authority/op_condition_edition_0_2_erased                                0.2 ok                     ok                         0.5
authority/op_not_permitted.una                                           d   ok                     ok                         loose, 0.5, as is
authority/pass_other_kind.una                                            d   ok                     ok                         loose, 0.5, as is
authority/pass_same_kind_ok.una                                          d   ok                     ok                         loose, 0.5, una fix
authority/pub_fn_param_without_uses.una                                  d   ok                     ok                         loose, 0.5, as is
authority/return_cap.una                                                 d   ok                     ok                         loose, 0.5, as is
authority/second_class_after_pure_argument.una                           d   +U2025                 +U2025                     manual
authority/second_class_type_argument.una                                 d   ok                     ok                         loose, 0.5, una fix
authority/second_class_wrapped_and_generic_value.una                     d   ok                     out                        dir 0.3
authority/sweep_authority_fails_type_argument.una                        d   ok                     pos                        dir 0.3
authority/sweep_authority_fn_variance.una                                d   -U3003                 -U3003 -U3006 +U3006       manual
authority/sweep_authority_uses_type_argument.una                         d   ok                     pos                        dir 0.3
authority/testing_function_as_value.una                                  d   ok                     ok                         loose, 0.5, una fix
authority/testing_handler_installed_by_with.una                          d   ok                     pos                        dir 0.3
authority/testing_in_handler_ok.una                                      d   ok                     ok                         loose, 0.5, as is
authority/testing_in_record_field.una                                    d   ok                     pos                        dir 0.3
authority/testing_outside_handlers.una                                   d   ok                     ok                         loose, 0.5, as is
authority/testing_via_handler                                            0.1 ok                     pos                        0.3
authority/two_effects_handling_clause.una                                d   ok                     ok                         loose, 0.5, una fix
authority/two_effects_if_line.una                                        d   ok                     ok                         loose, 0.5, as is
authority/u3013_advice                                                   0.2 ok                     pos                        0.3
authority/u3013_advice_followed                                          0.2 ok                     ok                         0.5
authority/ungranted_host_capability                                      0.1 ok                     ok                         0.5
authority/unhandled_failure.una                                          d   ok                     pos                        dir 0.3
authority/uses_dropped_in_list.una                                       d   ok                     ok                         loose, 0.5, as is
authority/value_uses_at_reference.una                                    d   ok                     ok                         loose, 0.5, as is
authority/value_uses_at_reference_0_2                                    0.2 ok                     ok                         0.5
authority/with_fewer_ops.una                                             d   ok                     ok                         loose, 0.5, as is
authority/with_other_kind.una                                            d   ok                     ok                         loose, 0.5, as is
fmt/canonical_layout.una                                                 d   ok                     ok                         loose, 0.5, una fix
fmt/comment_indentation.una                                              d   ok                     ok                         loose, 0.5, as is
fmt/constructor_field_order.una                                          d   ok                     ok                         loose, 0.5, as is
fmt/crlf_line_breaks.una                                                 d   ok                     ok                         loose, 0.5, as is
fmt/extra_blank_lines.una                                                d   ok                     ok                         loose, 0.5, as is
fmt/imported_constructor_order                                           0.1 ok                     -U7001                     0.3
fmt/inline_arm_body.una                                                  d   ok                     ok                         loose, 0.5, as is
fmt/joined_brackets.una                                                  d   ok                     ok                         loose, 0.5, as is
fmt/long_form_without_clauses.una                                        d   ok                     ok                         loose, 0.5, as is
fmt/memory_marked_block_body                                             0.2 ok                     ok                         0.5
fmt/missing_blank_line.una                                               d   ok                     ok                         loose, 0.5, as is
fmt/missing_final_line_break.una                                         d   ok                     ok                         loose, 0.5, as is
fmt/operator_spacing.una                                                 d   ok                     ok                         loose, 0.5, as is
fmt/sum_leading_bar.una                                                  d   ok                     ok                         loose, 0.5, as is
fmt/trailing_whitespace.una                                              d   ok                     ok                         loose, 0.5, as is
names/builtin_type_names_0_1                                             0.1 +U1002                 +U1002                     retire
names/builtin_type_names_0_2                                             0.2 ok                     ok                         0.5
names/constraint_names                                                   0.2 ok                     ok                         0.5
names/declared_requirement_ok.una                                        d   ok                     ok                         loose, 0.5, as is
names/duplicate_declaration.una                                          d   ok                     ok                         loose, 0.5, as is
names/duplicate_example.una                                              d   pos                    pos                        manual
names/duplicate_parameter.una                                            d   ok                     ok                         loose, 0.5, as is
names/duplicate_requirement.una                                          d   ok                     ok                         loose, 0.5, as is
names/duplicate_variant.una                                              d   ok                     ok                         loose, 0.5, as is
names/function_name_convention.una                                       d   ok                     ok                         loose, 0.5, as is
names/function_name_convention_ok.una                                    d   ok                     ok                         loose, 0.5, as is
names/generated_requirement_active.una                                   d   ok                     ok                         loose, 0.5, as is
names/import_cycle                                                       0.1 ok                     ok                         0.5
names/import_std_host.una                                                d   ok                     ok                         loose, 0.5, as is
names/import_std_host_clash.una                                          d   ok                     ok                         loose, 0.5, as is
names/import_std_host_http                                               0.2 ok                     ok                         0.5
names/import_std_host_http_0_1.una                                       d   -U1001                 -U1001                     retire
names/import_std_host_missing_name.una                                   d   ok                     ok                         loose, 0.5, as is
names/import_std_prelude.una                                             d   ok                     ok                         loose, 0.5, as is
names/kind_name_convention.una                                           d   ok                     ok                         loose, 0.5, as is
names/local_rebinding.una                                                d   ok                     pos                        dir 0.3
names/map_names_0_1                                                      0.1 +U1002                 +U1002                     retire
names/map_names_0_2                                                      0.2 ok                     ok                         0.5
names/module_path_match                                                  0.1 ok                     ok                         0.5
names/module_path_mismatch                                               0.1 ok                     ok                         0.5
names/module_path_not_reserved.una                                       d   ok                     ok                         loose, 0.5, as is
names/no_package_imports                                                 0.2 ok                     ok                         0.5
names/package_tour                                                       0.1 ok                     ok                         0.5
names/private_import                                                     0.1 ok                     ok                         0.5
names/requirement_id_convention.una                                      d   ok                     ok                         loose, 0.5, as is
names/reserved_module_prelude.una                                        d   ok                     ok                         loose, 0.5, una fix
names/reserved_module_std.una                                            d   ok                     ok                         loose, 0.5, as is
names/resolution_tour.una                                                d   ok                     +U7001                     dir 0.3
names/test_name_0_2                                                      0.2 +U0101                 +U0101                     retire
names/text_names_0_1                                                     0.1 -U1001                 -U1001                     retire
names/undeclared_operation_one_code.una                                  d   ok                     ok                         loose, 0.5, una fix
names/undeclared_requirement.una                                         d   ok                     ok                         loose, 0.5, as is
names/unknown_capability_operation.una                                   d   ok                     ok                         loose, 0.5, una fix
names/unknown_handler_given_list.una                                     d   ok                     ok                         loose, 0.5, as is
names/unknown_imported_name                                              0.1 ok                     ok                         0.5
names/unknown_in_empty_list.una                                          d   ok                     ok                         loose, 0.5, as is
names/unknown_in_generic_call.una                                        d   ok                     pos                        dir 0.3
names/unknown_kind_in_lambda_type.una                                    d   ok                     ok                         loose, 0.5, as is
names/unknown_module                                                     0.1 ok                     ok                         0.5
names/unknown_name_close_to_a_name.una                                   d   ok                     ok                         loose, 0.5, as is
names/unresolved_constructor.una                                         d   ok                     +U2001                     dir 0.3
names/unresolved_function.una                                            d   ok                     ok                         loose, 0.5, as is
names/unresolved_local.una                                               d   ok                     ok                         loose, 0.5, una fix
names/unresolved_type.una                                                d   ok                     ok                         loose, 0.5, as is
project/boundaries_edition_0_2                                           0.2 -U7002                 dir                        retire
project/boundaries_edition_0_2_erased                                    0.2 ok                     ok                         0.5
project/committed_lock_ok                                                0.1 ok                     ok                         0.5
project/every_manifest_key                                               0.1 ok                     ok                         0.5
project/listed_module_not_trusted                                        0.1 ok                     dir                        0.3
project/lock_encoding                                                    0.1 ok                     ok                         0.5
project/missing_lock                                                     0.1 ok                     dir                        0.3
project/profile_edition_0_2                                              0.2 -U7002                 dir                        retire
project/trusted_header_not_listed.una                                    d   ok                     ok                         loose, 0.5, as is
project/unknown_entry                                                    0.1 ok                     dir                        0.3
project/unknown_manifest_key                                             0.1 ok                     ok                         0.5
runtime/alias_reuse                                                      0.2 ok                     ok                         0.5
runtime/big_integer_thresholds                                           0.2 ok                     ok                         0.5
runtime/big_integers.una                                                 d   ok                     ok                         loose, 0.5, una fix
runtime/call_depth.una                                                   d   ok                     ok                         loose, 0.5, una fix
runtime/checked                                                          0.1 ok                     ok                         0.5
runtime/checked_sees_locals                                              0.1 ok                     ok                         0.5
runtime/constraint_native                                                0.2 ok                     +U0103                     0.3
runtime/constraint_runs                                                  0.2 ok                     ok                         0.5
runtime/constructor_declaration_order.una                                d   ok                     ok                         loose, 0.5, una fix
runtime/do_line_constructor_declaration_order.una                        d   ok                     ok                         loose, 0.5, una fix
runtime/edit_moves                                                       0.2 ok                     ok                         0.5
runtime/effect_polymorphism_run                                          0.2 ok                     ok                         0.5
runtime/error_binders_run.una                                            d   ok                     ok                         loose, 0.5, una fix
runtime/euclidean_division.una                                           d   ok                     ok                         loose, 0.5, una fix
runtime/euclidean_division_signs.una                                     d   ok                     ok                         loose, 0.5, as is
runtime/evaluation_order_do_lines.una                                    d   ok                     ok                         loose, 0.5, una fix
runtime/exact_predicates                                                 0.2 ok                     ok                         0.5
runtime/example_sees_quiet_operations.una                                d   ok                     ok                         loose, 0.5, una fix
runtime/examples_fail.una                                                d   ok                     ok                         loose, 0.5, una fix
runtime/examples_pass.una                                                d   ok                     ok                         loose, 0.5, una fix
runtime/fail_variant_declaration_order.una                               d   ok                     ok                         loose, 0.5, as is
runtime/fails_of_relay                                                   0.2 +U3026                 +U3026                     manual
runtime/failures_and_handling.una                                        d   ok                     ok                         loose, 0.5, una fix
runtime/failures_release_their_values.una                                d   ok                     ok                         loose, 0.5, una fix
runtime/fake_hash_seeds.una                                              d   ok                     +U7001                     dir 0.3
runtime/files_component_not_directory                                    0.2 ok                     ok                         0.5
runtime/files_missing_directory                                          0.2 ok                     ok                         0.5
runtime/files_missing_final_component                                    0.2 ok                     ok                         0.5
runtime/fixed_results_at_the_edges                                       0.2 ok                     ok                         0.5
runtime/fixed_width_methods                                              0.2 ok                     ok                         0.5
runtime/for_loop_deep_values                                             0.2 ok                     ok                         0.5
runtime/for_loop_runs                                                    0.2 ok                     ok                         0.5
runtime/function_values_deep                                             0.2 ok                     ok                         0.5
runtime/generic_fold_run                                                 0.2 ok                     ok                         0.5
runtime/handlers.una                                                     d   ok                     ok                         loose, 0.5, una fix
runtime/handlers_fail_and_nest.una                                       d   ok                     ok                         loose, 0.5, una fix
runtime/host_text_file_not_utf8                                          0.2 ok                     pos                        0.3
runtime/host_text_file_not_utf8_0_1                                      0.1 ok                     pos                        0.3
runtime/in_place_aliasing                                                0.2 ok                     ok                         0.5
runtime/integer_edges.una                                                d   ok                     ok                         loose, 0.5, una fix
runtime/json_run                                                         0.2 ok                     ok                         0.5
runtime/kinds_lists_and_closures.una                                     d   ok                     +U7001                     dir 0.3
runtime/let_of_a_binding.una                                             d   ok                     ok                         loose, 0.5, una fix
runtime/loop_bound_state                                                 0.2 ok                     ok                         0.5
runtime/loop_state_after_0_2                                             0.2 ok                     ok                         0.5
runtime/machine_widths                                                   0.2 ok                     ok                         0.5
runtime/main_fails.una                                                   d   ok                     ok                         loose, 0.5, as is
runtime/main_returns_ok.una                                              d   ok                     ok                         loose, 0.5, as is
runtime/maps_run                                                         0.2 ok                     ok                         0.5
runtime/memory_runs                                                      0.2 ok                     ok                         0.5
runtime/op_arg_names                                                     0.1 ok                     ok                         0.5
runtime/parse_int_cap                                                    0.2 ok                     ok                         0.5
runtime/prelude_edge_cases.una                                           d   ok                     ok                         loose, 0.5, una fix
runtime/prelude_functions.una                                            d   ok                     ok                         loose, 0.5, una fix
runtime/prelude_meanings.una                                             d   ok                     +U7001                     dir 0.3
runtime/prelude_meanings_run                                             0.2 ok                     ok                         0.5
runtime/print_hashed                                                     0.2 ok                     ok                         0.5
runtime/print_values                                                     0.2 ok                     ok                         0.5
runtime/recursive_kinds_run                                              0.2 ok                     ok                         0.5
runtime/short_circuit_and_interpolation.una                              d   ok                     ok                         loose, 0.5, una fix
runtime/startup_grants.una                                               d   ok                     ok                         loose, 0.5, una fix
runtime/task_appends                                                     0.2 ok                     ok                         0.5
runtime/task_depth_limit                                                 0.2 ok                     ok                         0.5
runtime/task_depth_runs                                                  0.2 ok                     ok                         0.5
runtime/text_append                                                      0.2 ok                     ok                         0.5
runtime/text_interpolation.una                                           d   ok                     ok                         loose, 0.5, una fix
runtime/text_reads_in_place                                              0.2 ok                     ok                         0.5
runtime/text_run                                                         0.2 ok                     ok                         0.5
runtime/together_moves                                                   0.2 ok                     ok                         0.5
runtime/together_runs                                                    0.2 ok                     ok                         0.5
runtime/together_traces                                                  0.2 ok                     ok                         0.5
runtime/together_two_words                                               0.2 ok                     ok                         0.5
runtime/trace_redaction.una                                              d   ok                     +U7001                     dir 0.3
runtime/unchecked_edges                                                  0.2 ok                     ok                         0.5
runtime/variant_constructor_declaration_order.una                        d   ok                     ok                         loose, 0.5, una fix
runtime/when_arms.una                                                    d   ok                     ok                         loose, 0.5, una fix
security/annotated_let_under_pc.una                                      d   ok                     pos                        dir 0.3
security/argument_above_accepts.una                                      d   ok                     ok                         loose, 0.5, as is
security/at_secret_index.una                                             d   ok                     ok                         loose, 0.5, as is
security/branch_then_field.una                                           d   ok                     ok                         loose, 0.5, una fix
security/branch_then_len.una                                             d   ok                     ok                         loose, 0.5, una fix
security/branch_then_when.una                                            d   ok                     ok                         loose, 0.5, una fix
security/checked_on_secret                                               0.1 ok                     ok                         0.5
security/checked_secret.una                                              d   ok                     ok                         loose, 0.5, as is
security/classic_implicit_flow.una                                       d   ok                     ok                         loose, 0.5, as is
security/clauses_not_label_checked.una                                   d   ok                     ok                         loose, 0.5, as is
security/comparison_text.una                                             d   ok                     ok                         loose, 0.5, as is
security/constraint_labels                                               0.2 ok                     ok                         0.5
security/decided_argument_to_function_0_1                                0.1 -U4001                 -U4001                     manual
security/decided_argument_to_prelude_callback_0_1                        0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/declared_category_ok                                            0.1 ok                     ok                         0.5
security/declassification_tour                                           0.1 ok                     ok                         0.5
security/do_line_branch_raises_pc.una                                    d   ok                     ok                         loose, 0.5, una fix
security/do_line_pc_bottom.una                                           d   ok                     ok                         loose, 0.5, una fix
security/edit_flow_generic                                               0.2 ok                     ok                         0.5
security/edit_label_functions                                            0.2 ok                     pos                        0.3
security/edit_label_unsolved                                             0.2 ok                     pos                        0.3
security/edit_label_variables                                            0.2 ok                     ok                         0.5
security/edit_label_variables_calls                                      0.2 ok                     ok                         0.5
security/edit_label_variables_fixed                                      0.2 ok                     ok                         0.5
security/edit_label_variables_instances                                  0.2 ok                     ok                         0.5
security/edit_label_variables_leaks                                      0.2 ok                     ok                         0.5
security/edit_label_variables_order                                      0.2 ok                     pos                        0.3
security/edit_order_if_no_loop                                           0.2 ok                     ok                         0.5
security/edit_order_list_of_lists_accepted                               0.2 ok                     ok                         0.5
security/edit_order_list_of_lists_leak                                   0.2 ok                     ok                         0.5
security/edit_order_list_of_options_leak                                 0.2 ok                     ok                         0.5
security/edit_order_loop_closure                                         0.2 ok                     ok                         0.5
security/edit_order_loop_edit_param                                      0.2 ok                     ok                         0.5
security/edit_order_loop_fold                                            0.2 ok                     ok                         0.5
security/edit_order_loop_generic_init                                    0.2 ok                     ok                         0.5
security/edit_order_loop_list                                            0.2 ok                     ok                         0.5
security/edit_order_loop_map                                             0.2 ok                     ok                         0.5
security/edit_order_loop_map_key                                         0.2 ok                     ok                         0.5
security/edit_order_loop_map_key_equality                                0.2 ok                     ok                         0.5
security/edit_order_loop_nested_list                                     0.2 ok                     ok                         0.5
security/edit_order_loop_nested_list_of_options                          0.2 ok                     ok                         0.5
security/edit_order_loop_nested_map                                      0.2 ok                     ok                         0.5
security/edit_order_loop_nested_map_key                                  0.2 ok                     ok                         0.5
security/edit_order_loop_nested_map_of_maps                              0.2 ok                     ok                         0.5
security/edit_order_loop_nested_option                                   0.2 ok                     ok                         0.5
security/edit_order_loop_nested_result                                   0.2 ok                     ok                         0.5
security/edit_order_loop_option                                          0.2 ok                     ok                         0.5
security/edit_order_loop_result_err                                      0.2 ok                     ok                         0.5
security/edit_order_loop_result_ok                                       0.2 ok                     ok                         0.5
security/edit_order_loop_text                                            0.2 ok                     ok                         0.5
security/edit_order_loop_together                                        0.2 ok                     ok                         0.5
security/edit_order_map_of_lists_accepted                                0.2 ok                     ok                         0.5
security/edit_order_map_of_lists_leak                                    0.2 ok                     ok                         0.5
security/edit_order_map_of_maps_inner_key_leak                           0.2 ok                     ok                         0.5
security/edit_order_map_of_maps_of_lists_accepted                        0.2 ok                     ok                         0.5
security/edit_order_map_of_maps_of_lists_leak                            0.2 ok                     ok                         0.5
security/edit_order_option_of_list_accepted                              0.2 ok                     ok                         0.5
security/edit_order_option_of_list_leak                                  0.2 ok                     ok                         0.5
security/effect_in_lambda_under_pc.una                                   d   ok                     ok                         loose, 0.5, as is
security/effect_polymorphism_flow                                        0.2 ok                     pos                        0.3
security/effect_polymorphism_relay                                       0.2 ok                     -U4001 -U4002 +U4001 +U4002 0.3
security/effectful_labeled_predicate                                     0.2 ok                     pos                        0.3
security/error_payload_use.una                                           d   ok                     ok                         loose, 0.5, una fix
security/exempt_expect_secret_result.una                                 d   ok                     ok                         loose, 0.5, una fix
security/explicit_flow.una                                               d   ok                     ok                         loose, 0.5, as is
security/fail_payload.una                                                d   ok                     ok                         loose, 0.5, as is
security/fail_under_secret_pc.una                                        d   ok                     ok                         loose, 0.5, as is
security/failing_call_under_secret_pc.una                                d   ok                     pos                        dir 0.3
security/files_path_failure_0_1                                          0.1 ok                     ok                         0.5
security/filter_len.una                                                  d   pos                    pos                        manual
security/fn_param_contravariance.una                                     d   ok                     ok                         loose, 0.5, as is
security/fn_param_label_drop.una                                         d   ok                     ok                         loose, 0.5, as is
security/fnvalue_under_pc.una                                            d   ok                     ok                         loose, 0.5, as is
security/fold_append_leaks.una                                           d   +U2026                 +U2026 +U7001              manual
security/fold_public_initial.una                                         d   ok                     ok                         loose, 0.5, as is
security/for_loop_labels                                                 0.2 ok                     ok                         0.5
security/g67_l00_t00                                                     0.2 ok                     ok                         0.5
security/g67_l01_t01                                                     0.2 ok                     ok                         0.5
security/g67_l02_t02                                                     0.2 ok                     ok                         0.5
security/g67_l03_when                                                    0.2 ok                     ok                         0.5
security/g67_l04_filterlen                                               0.2 ok                     ok                         0.5
security/g67_l05_firstwhere                                              0.2 ok                     ok                         0.5
security/g67_l06_foldcount                                               0.2 ok                     dir                        0.3
security/g67_l07_failchannel                                             0.2 ok                     ok                         0.5
security/g67_l08_effect                                                  0.2 ok                     ok                         0.5
security/g67_l09_together                                                0.2 ok                     ok                         0.5
security/g67_l10_optionpresence                                          0.2 ok                     ok                         0.5
security/g67_l11_optionpayload                                           0.2 ok                     ok                         0.5
security/g67_l12_resulterr                                               0.2 ok                     ok                         0.5
security/g67_l13_plainkind                                               0.2 ok                     ok                         0.5
security/g67_l14_nested                                                  0.2 ok                     dir                        0.3
security/g67_l15_fnresult                                                0.2 ok                     ok                         0.5
security/g67_l16_fnchosen                                                0.2 ok                     ok                         0.5
security/g67_l17_fnparam                                                 0.2 ok                     ok                         0.5
security/g67_l18_mixed                                                   0.2 ok                     ok                         0.5
security/g67_l18b_mixedlist                                              0.2 ok                     ok                         0.5
security/g67_l18c_mixedoption                                            0.2 ok                     ok                         0.5
security/g67_l18d_mixedfn                                                0.2 ok                     ok                         0.5
security/g67_l18e_mixedkind                                              0.2 ok                     ok                         0.5
security/g67_l19_mixedinlist                                             0.2 ok                     ok                         0.5
security/g67_l19b_mixedelem                                              0.2 ok                     dir                        0.3
security/g67_l20_mutual3                                                 0.2 ok                     ok                         0.5
security/g67_l20b_mutualswap                                             0.2 ok                     ok                         0.5
security/g67_l20c_mutualswap                                             0.2 ok                     dir                        0.3
security/g67_l20c_mutualswap_mirror                                      0.2 ok                     dir                        0.3
security/g67_l21_recfold                                                 0.2 ok                     dir                        0.3
security/g67_l22_recfnvalue                                              0.2 ok                     ok                         0.5
security/g67_l23_fnvalue_map                                             0.2 ok                     dir                        0.3
security/g67_l24_fnvalue_fold                                            0.2 ok                     ok                         0.5
security/g67_l25_fnvalue_let                                             0.2 ok                     ok                         0.5
security/g67_l26_userhof                                                 0.2 ok                     ok                         0.5
security/g67_l27_capture                                                 0.2 ok                     ok                         0.5
security/g67_l28_predcall                                                0.2 ok                     dir                        0.3
security/g67_l29_nongeneric_param                                        0.2 ok                     ok                         0.5
security/g67_l29b_nongeneric_into_t                                      0.2 ok                     ok                         0.5
security/g67_l30_callerpc                                                0.2 ok                     ok                         0.5
security/g67_l31_secretfn_filter                                         0.2 ok                     ok                         0.5
security/g67_l32_filter_threshold                                        0.2 ok                     ok                         0.5
security/g67_l32b_filter_threshold_elems                                 0.2 ok                     ok                         0.5
security/g67_l33_firstwhere_effect                                       0.2 ok                     pos                        0.3
security/g67_l33b_fw_effect_ret                                          0.2 ok                     pos                        0.3
security/g67_l33c_fw_effect_secretlist                                   0.2 ok                     pos                        0.3
security/g67_l33d_fw_effect_tail                                         0.2 ok                     ok                         0.5
security/g67_l33e_fw_effect_param                                        0.2 ok                     ok                         0.5
security/g67_l33f_fw_lambda_capture                                      0.2 ok                     pos                        0.3
security/g67_l33g_fw_generic_pivot                                       0.2 ok                     pos                        0.3
security/g67_l33h_fw_letlambda                                           0.2 ok                     pos                        0.3
security/g67_l33i_fw_param                                               0.2 ok                     +U7007                     0.3
security/g67_l33j_fw_console                                             0.2 ok                     pos                        0.3
security/g67_l34_insert_secret                                           0.2 ok                     ok                         0.5
security/g67_l35_rankedby_secret                                         0.2 ok                     dir                        0.3
security/g67_l36_tag_by_index                                            0.2 ok                     ok                         0.5
security/g67_l37_print                                                   0.2 ok                     ok                         0.5
security/g67_l38_pubfield                                                0.2 ok                     ok                         0.5
security/g67_l39_pubgeneric                                              0.2 ok                     ok                         0.5
security/g67_l40_listt_noncmp_elem                                       0.2 ok                     dir                        0.3
security/g67_l41_fn_returning_list                                       0.2 ok                     ok                         0.5
security/g67_l42_option_of_list                                          0.2 ok                     ok                         0.5
security/g67_l43_mutable                                                 0.2 ok                     ok                         0.5
security/g67_l44_generic_secretlabel_u                                   0.2 ok                     ok                         0.5
security/g67_l45_contains                                                0.2 ok                     ok                         0.5
security/g67_l50_param_pos_inner_list                                    0.2 ok                     ok                         0.5
security/g67_l51_param_pos_inner_option                                  0.2 ok                     ok                         0.5
security/g67_l52_param_pos_when                                          0.2 ok                     ok                         0.5
security/g67_l53_param_pos_ord                                           0.2 ok                     ok                         0.5
security/g67_l54_param_pos_kindfield                                     0.2 ok                     ok                         0.5
security/g67_l55_param_pos_print                                         0.2 ok                     ok                         0.5
security/g67_l56_param_elem                                              0.2 ok                     dir                        0.3
security/g67_l57_param_option_payload                                    0.2 ok                     ok                         0.5
security/g67_l58_param_top_contains                                      0.2 ok                     ok                         0.5
security/g67_l59_inferred_uses                                           0.2 ok                     ok                         0.5
security/g67_l60_rl_if                                                   0.2 ok                     ok                         0.5
security/g67_l61_option_t_presence                                       0.2 ok                     ok                         0.5
security/g67_l62_result_t                                                0.2 ok                     ok                         0.5
security/g67_l63_two_params_partial                                      0.2 ok                     ok                         0.5
security/g67_l_chain10                                                   0.2 ok                     ok                         0.5
security/g67_l_chain200                                                  0.2 ok                     ok                         0.5
security/g67_l_chain63                                                   0.2 ok                     ok                         0.5
security/g67_l_chain64                                                   0.2 ok                     ok                         0.5
security/g67_l_chain70                                                   0.2 ok                     ok                         0.5
security/g67b_c80_identity_composite                                     0.2 ok                     ok                         0.5
security/g67b_c81_second_composite                                       0.2 ok                     ok                         0.5
security/g67b_c82_pick_public_cond_composite                             0.2 ok                     ok                         0.5
security/g67b_c83_wrap_elem                                              0.2 ok                     ok                         0.5
security/g67b_f01_fn_result_t                                            0.2 ok                     ok                         0.5
security/g67b_f02_fn_param_t                                             0.2 ok                     ok                         0.5
security/g67b_f03_fn_param_of_param_t                                    0.2 ok                     dir                        0.3
security/g67b_f03b_fn_param_of_param_t_inferred                          0.2 ok                     ok                         0.5
security/g67b_f03c_fn_param_of_param_int                                 0.2 ok                     ok                         0.5
security/g67b_f03d_fn_param_of_param_u                                   0.2 ok                     dir                        0.3
security/g67b_f03e_param_of_param_direct                                 0.2 ok                     ok                         0.5
security/g67b_f04_fn_result_kind                                         0.2 ok                     ok                         0.5
security/g67b_f05_map_chosen                                             0.2 ok                     dir                        0.3
security/g67b_f06_effect_callback                                        0.2 ok                     ok                         0.5
security/g67b_f07_named_generic_callback                                 0.2 ok                     ok                         0.5
security/g67b_f08_secret_scalar_still_caught                             0.2 ok                     ok                         0.5
security/g67b_f09_two_params_callback                                    0.2 ok                     ok                         0.5
security/g67b_f10_option_t_callback                                      0.2 ok                     ok                         0.5
security/g67b_f11_list_t_callback                                        0.2 ok                     ok                         0.5
security/g67b_f12_kind_secret_field_callback                             0.2 ok                     ok                         0.5
security/g67b_f13_ctl_callback_public                                    0.2 ok                     ok                         0.5
security/g67b_n01_opt_payload                                            0.2 ok                     ok                         0.5
security/g67b_n02_kind_generic_field                                     0.2 ok                     ok                         0.5
security/g67b_n03_nested_list                                            0.2 ok                     ok                         0.5
security/g67b_n03b_nested_list_inner                                     0.2 ok                     ok                         0.5
security/g67b_n04_fn_in_u                                                0.2 ok                     ok                         0.5
security/g67b_n04b_fn_result_u                                           0.2 ok                     ok                         0.5
security/g67b_n05_two_params_one_compared                                0.2 ok                     ok                         0.5
security/g67b_n05b_two_params_elem                                       0.2 ok                     ok                         0.5
security/g67b_n05c_two_params_for                                        0.2 ok                     ok                         0.5
security/g67b_n05d_two_params_fold                                       0.2 ok                     ok                         0.5
security/g67b_n06_elem_param_pos                                         0.2 ok                     ok                         0.5
security/g67b_n06b_let_then_return                                       0.2 ok                     ok                         0.5
security/g67b_n06c_mutable_choice                                        0.2 ok                     ok                         0.5
security/g67b_n06d_via_helper                                            0.2 ok                     ok                         0.5
security/g67b_n06e_contains_choice                                       0.2 ok                     ok                         0.5
security/g67b_n06f_for_choice                                            0.2 ok                     ok                         0.5
security/g67b_n06g_option_u_choice                                       0.2 ok                     ok                         0.5
security/g67b_n06h_param_into_kind                                       0.2 ok                     ok                         0.5
security/g67b_n06i_firstwhere_choice                                     0.2 ok                     ok                         0.5
security/g67b_n06j_filter_choice                                         0.2 ok                     ok                         0.5
security/g67b_n06k_filter_choice_elem                                    0.2 ok                     ok                         0.5
security/g67b_n07_poly_rec_swap                                          0.2 ok                     pos                        0.3
security/g67b_n07b_mutual_swap_meaningful                                0.2 ok                     pos                        0.3
security/g67b_n07c_l20b_odd                                              0.2 ok                     pos                        0.3
security/g67b_n07d_l20b_meaningful                                       0.2 ok                     pos                        0.3
security/g67b_n07e_swap_into_result_pos                                  0.2 ok                     ok                         0.5
security/g67b_n07f_swap_cross                                            0.2 ok                     ok                         0.5
security/g67b_p01_lambda_wraps_named                                     0.2 ok                     pos                        0.3
security/g67b_p04_let_named                                              0.2 ok                     pos                        0.3
security/g67b_p05_named_fails                                            0.2 ok                     pos                        0.3
security/g67b_p05b_lambda_fails                                          0.2 ok                     pos                        0.3
security/g67b_p05c_public_result_fails_secret_pc                         0.2 ok                     ok                         0.5
security/g67b_p05d_generic_named_fails                                   0.2 ok                     pos                        0.3
security/g67b_p06_generic_named_value                                    0.2 ok                     pos                        0.3
security/g67b_p06b_generic_named_value_cmp                               0.2 ok                     pos                        0.3
security/g67b_p07_user_hof_passes_on                                     0.2 ok                     pos                        0.3
security/g67b_p07b_user_hof_lambda                                       0.2 ok                     pos                        0.3
security/g67b_p07c_user_hof_generic_elems                                0.2 ok                     pos                        0.3
security/g67b_p08_secret_chosen_fn                                       0.2 ok                     pos                        0.3
security/g67b_p09_filter_named_effect                                    0.2 ok                     ok                         0.5
security/g67b_p10_passthrough_generic                                    0.2 ok                     ok                         0.5
security/g67b_p11_fw_public_result_secret_elems_effect                   0.2 ok                     ok                         0.5
security/g67c_a19_fn_result_t_choice                                     0.2 ok                     ok                         0.5
security/g67c_a19_fn_result_t_choice_c                                   0.2 ok                     ok                         0.5
security/g67c_a20_fold_max_like                                          0.2 ok                     dir                        0.3
security/g67c_a20_fold_max_like_c                                        0.2 ok                     dir                        0.3
security/g67c_b04_hof_passes_data_on                                     0.2 ok                     ok                         0.5
security/g67c_b04_hof_passes_data_on_c                                   0.2 ok                     ok                         0.5
security/g67c_b04c_hof_lambda_wrap                                       0.2 ok                     dir                        0.3
security/g67c_b04c_hof_lambda_wrap_c                                     0.2 ok                     dir                        0.3
security/g67c_b05b_fn_returned_to_caller                                 0.2 ok                     ok                         0.5
security/g67c_b05b_fn_returned_to_caller_c                               0.2 ok                     ok                         0.5
security/g67c_b06_curry_k_first                                          0.2 ok                     ok                         0.5
security/g67c_b06_curry_k_first_c                                        0.2 ok                     ok                         0.5
security/g67c_b07_map_with_k                                             0.2 ok                     ok                         0.5
security/g67c_b07_map_with_k_c                                           0.2 ok                     ok                         0.5
security/g67c_b08_fold_with_k                                            0.2 ok                     dir                        0.3
security/g67c_b08_fold_with_k_c                                          0.2 ok                     dir                        0.3
security/g67c_b09_firstwhere_with_k                                      0.2 ok                     dir                        0.3
security/g67c_b09_firstwhere_with_k_c                                    0.2 ok                     dir                        0.3
security/g67c_g01_mutable_then_k                                         0.2 ok                     ok                         0.5
security/g67c_g01_mutable_then_k_c                                       0.2 ok                     ok                         0.5
security/g67c_g02_for_then_k                                             0.2 ok                     ok                         0.5
security/g67c_g02_for_then_k_c                                           0.2 ok                     ok                         0.5
security/g67c_g15_tapp_into_public_field                                 0.2 ok                     ok                         0.5
security/g67c_g15_tapp_into_public_field_c                               0.2 ok                     ok                         0.5
security/g67c_g18_edit_then_return                                       0.2 ok                     ok                         0.5
security/g67c_g18_edit_then_return_c                                     0.2 ok                     ok                         0.5
security/gate1_list_shapes.una                                           d   -U4001                 +U7001                     manual
security/generic_box.una                                                 d   ok                     ok                         loose, 0.5, as is
security/generic_equality.una                                            d   ok                     ok                         loose, 0.5, una fix
security/generic_equality_twin.una                                       d   ok                     ok                         loose, 0.5, as is
security/generic_filter_count.una                                        d   -U4001                 -U4001                     manual
security/generic_first_where.una                                         d   -U4001                 -U4001                     manual
security/generic_fn_value_let_label.una                                  d   ok                     ok                         loose, 0.5, una fix
security/generic_fold_append.una                                         d   ok                     +U7001                     dir 0.3
security/generic_function_passed_for_of                                  0.2 ok                     ok                         0.5
security/generic_function_passed_for_of_secret                           0.2 ok                     ok                         0.5
security/generic_hof.una                                                 d   +U0101                 +U0101                     manual
security/generic_identity.una                                            d   ok                     ok                         loose, 0.5, as is
security/generic_result_labels.una                                       d   ok                     ok                         loose, 0.5, una fix
security/generic_result_summaries                                        0.2 ok                     ok                         0.5
security/generic_result_summary_leaks                                    0.2 +U0101                 +U0101 +U7001              manual
security/generic_result_summary_leaks_0_1                                0.1 +U0101                 +U0101 +U7001              manual
security/generic_symbolic_pc.una                                         d   ok                     ok                         loose, 0.5, as is
security/handler_arg_secret.una                                          d   ok                     ok                         loose, 0.5, as is
security/handler_fail_pc.una                                             d   ok                     ok                         loose, 0.5, as is
security/handler_param_sink.una                                          d   ok                     ok                         loose, 0.5, as is
security/handler_pc.una                                                  d   ok                     ok                         loose, 0.5, una fix
security/handler_result.una                                              d   ok                     ok                         loose, 0.5, as is
security/handler_secret_param_result.una                                 d   ok                     ok                         loose, 0.5, as is
security/handler_worst_caller.una                                        d   ok                     ok                         loose, 0.5, una fix
security/hashed_compare_print.una                                        d   ok                     ok                         loose, 0.5, as is
security/hmac_data_any_label.una                                         d   ok                     ok                         loose, 0.5, as is
security/hmac_handler_worst_caller.una                                   d   ok                     ok                         loose, 0.5, as is
security/hmac_secret_key_name.una                                        d   ok                     ok                         loose, 0.5, as is
security/hmac_under_secret_pc.una                                        d   ok                     pos                        dir 0.3
security/hmac_without_policy.una                                         d   ok                     ok                         loose, 0.5, as is
security/hof_annotated_nested__effect__if                                0.1 -U4002                 -U4002                     manual
security/hof_annotated_nested__effect__if__control                       0.1 ok                     ok                         0.5
security/hof_annotated_nested__effect__if_in_if                          0.1 -U4002                 dir                        manual
security/hof_annotated_nested__effect__if_in_if__control                 0.1 ok                     ok                         0.5
security/hof_annotated_nested__effect__let                               0.1 -U4002                 -U4002                     manual
security/hof_annotated_nested__effect__let__control                      0.1 ok                     ok                         0.5
security/hof_annotated_nested__effect__let_if_block                      0.1 -U4002                 -U4002                     manual
security/hof_annotated_nested__effect__let_if_block__control             0.1 ok                     ok                         0.5
security/hof_annotated_nested__effect__let_when                          0.1 -U4002                 -U4002                     manual
security/hof_annotated_nested__effect__let_when__control                 0.1 ok                     ok                         0.5
security/hof_annotated_nested__effect__list                              0.1 -U4002                 -U4002                     manual
security/hof_annotated_nested__effect__list__control                     0.1 ok                     ok                         0.5
security/hof_annotated_nested__effect__nested_wrappers                   0.1 -U4002                 -U4002                     manual
security/hof_annotated_nested__effect__nested_wrappers__control          0.1 ok                     ok                         0.5
security/hof_annotated_nested__effect__option                            0.1 -U4002                 -U4002                     manual
security/hof_annotated_nested__effect__option__control                   0.1 ok                     ok                         0.5
security/hof_annotated_nested__effect__parens                            0.1 -U4002                 -U4002                     manual
security/hof_annotated_nested__effect__parens__control                   0.1 ok                     ok                         0.5
security/hof_annotated_nested__effect__parens_effect                     0.1 -U4002                 -U4002                     manual
security/hof_annotated_nested__effect__parens_effect__control            0.1 ok                     ok                         0.5
security/hof_annotated_nested__effect__record                            0.1 -U4002                 -U4002                     manual
security/hof_annotated_nested__effect__record__control                   0.1 ok                     ok                         0.5
security/hof_annotated_nested__effect__record_literal_field              0.1 -U4002                 -U4002                     manual
security/hof_annotated_nested__effect__record_literal_field__control     0.1 ok                     ok                         0.5
security/hof_annotated_nested__failure__if_fail                          0.1 -U4002                 -U4001 -U4002 +U4001       manual
security/hof_annotated_nested__failure__if_fail__control                 0.1 +U3025                 +U3025                     manual
security/hof_annotated_nested__result__prelude_attempt                   0.1 ok                     pos                        0.3
security/hof_annotated_nested__result__prelude_if                        0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/hof_annotated_nested__result__prelude_if__control               0.1 ok                     ok                         0.5
security/hof_annotated_nested__result__prelude_if_in_if                  0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/hof_annotated_nested__result__prelude_if_in_if__control         0.1 ok                     ok                         0.5
security/hof_annotated_nested__result__prelude_inner_inferred            0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/hof_annotated_nested__result__prelude_inner_inferred__control   0.1 ok                     ok                         0.5
security/hof_annotated_nested__result__prelude_let                       0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/hof_annotated_nested__result__prelude_let__control              0.1 ok                     ok                         0.5
security/hof_annotated_nested__result__prelude_let_if_block              0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/hof_annotated_nested__result__prelude_let_if_block__control     0.1 ok                     ok                         0.5
security/hof_annotated_nested__result__prelude_let_when                  0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/hof_annotated_nested__result__prelude_let_when__control         0.1 ok                     ok                         0.5
security/hof_annotated_nested__result__prelude_nested_wrappers           0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/hof_annotated_nested__result__prelude_nested_wrappers__control  0.1 ok                     ok                         0.5
security/hof_annotated_nested__result__prelude_parens                    0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/hof_annotated_nested__result__prelude_parens__control           0.1 ok                     ok                         0.5
security/hof_annotated_nested__result__prelude_partial_annotation        0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/hof_annotated_nested__result__prelude_partial_annotation__control 0.1 ok                     ok                         0.5
security/hof_annotated_nested__result__prelude_record_literal_field      0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/hof_annotated_nested__result__prelude_record_literal_field__control 0.1 ok                     ok                         0.5
security/hof_annotated_nested__result__prelude_returned                  0.1 -U4001 -U4003          -U4001 -U4003              manual
security/hof_annotated_nested__result__prelude_returned__control         0.1 -U4001 -U4003          -U4001 -U4003              manual
security/hof_attempt__failure                                            0.1 -U4002 -U4003          -U4001 -U4002 -U4003 +U4001 manual
security/hof_attempt__failure__callee                                    0.1 -U4002 -U4003          -U4001 -U4002 -U4003 +U4001 manual
security/hof_attempt__failure__callee__control                           0.1 ok                     ok                         0.5
security/hof_attempt__failure__control                                   0.1 ok                     ok                         0.5
security/hof_boundary__effect__inferred_if                               0.1 -U4001 -U4002          -U4001 -U4002              manual
security/hof_boundary__effect__inferred_if__control                      0.1 ok                     ok                         0.5
security/hof_boundary__effect__lambda_between                            0.1 -U4001                 -U4001                     manual
security/hof_boundary__effect__lambda_between__control                   0.1 ok                     ok                         0.5
security/hof_boundary__effect__lambda_between_callee                     0.1 -U4001                 -U4001                     manual
security/hof_boundary__effect__lambda_between_callee__control            0.1 ok                     ok                         0.5
security/hof_boundary__effect__mixed_params                              0.1 -U4002                 -U4002                     manual
security/hof_boundary__effect__mixed_params__control                     0.1 -U4002                 -U4002                     manual
security/hof_boundary__effect__mixed_params_parens                       0.1 -U4002                 -U4002                     manual
security/hof_boundary__effect__mixed_params_parens__control              0.1 -U4002                 -U4002                     manual
security/hof_boundary__effect__unrelated_annotated                       0.1 -U4002                 -U4002                     manual
security/hof_boundary__result__prelude_mixed_params                      0.1 ok                     dir                        0.3
security/hof_callback_in_data__effect__list                              0.1 -U4002                 -U4002                     manual
security/hof_callback_in_data__effect__record                            0.1 -U4002                 -U4002                     manual
security/hof_callback_in_data__effect__record__control                   0.1 ok                     ok                         0.5
security/hof_captured_decision__effect                                   0.1 -U4001                 -U4001                     manual
security/hof_captured_decision__effect__callee                           0.1 ok                     ok                         0.5
security/hof_captured_decision__effect__control                          0.1 ok                     ok                         0.5
security/hof_decided_function__effect__user_generic_callee               0.1 -U4002                 -U4002                     manual
security/hof_decided_function__result__direct                            0.1 ok                     ok                         0.5
security/hof_decided_function__result__user_generic                      0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/hof_direct_param__effect                                        0.1 -U4001                 -U4001                     manual
security/hof_direct_param__effect__control                               0.1 ok                     ok                         0.5
security/hof_direct_param__failure                                       0.1 -U4001                 -U4001 -U4002 +U4002       manual
security/hof_direct_param__failure__control                              0.1 ok                     ok                         0.5
security/hof_direct_param__result                                        0.1 -U4001                 -U4001                     manual
security/hof_direct_param__result__control                               0.1 ok                     ok                         0.5
security/hof_example__result                                             0.1 ok                     ok                         0.5
security/hof_function_value__decided_argument                            0.1 -U4001                 -U4001                     manual
security/hof_function_value__decided_argument__control_0_2               0.2 ok                     ok                         0.5
security/hof_handler_install__effect                                     0.1 ok                     ok                         0.5
security/hof_handler_op__effect                                          0.1 -U4001                 -U4001                     manual
security/hof_handler_op__effect__control                                 0.1 ok                     ok                         0.5
security/hof_if_error_use__failure__callee                               0.1 -U4002                 -U4001 -U4002 +U4001       manual
security/hof_if_error_use__failure__callee__control                      0.1 ok                     ok                         0.5
security/hof_launder__effect__generic_identity                           0.1 -U4001                 -U4001                     manual
security/hof_launder__effect__generic_identity__control                  0.1 -U4001                 -U4001                     manual
security/hof_launder__effect__let_annotation_callee                      0.1 ok                     pos                        0.3
security/hof_launder__effect__let_annotation_callee__control             0.1 ok                     ok                         0.5
security/hof_launder__effect__let_annotation_direct                      0.1 ok                     pos                        0.3
security/hof_launder__effect__let_annotation_direct__control             0.1 ok                     ok                         0.5
security/hof_launder__effect__nested_applied                             0.1 -U4001 -U4002          -U4001 -U4002              manual
security/hof_launder__effect__nested_applied__control                    0.1 ok                     ok                         0.5
security/hof_launder__effect__nested_prelude                             0.1 -U4001 -U4002          -U4001 -U4002              manual
security/hof_launder__effect__nested_prelude__control                    0.1 ok                     ok                         0.5
security/hof_launder__result__let_annotation_direct                      0.1 ok                     pos                        0.3
security/hof_launder__result__let_annotation_direct__control             0.1 ok                     ok                         0.5
security/hof_launder__result__let_annotation_prelude                     0.1 ok                     pos                        0.3
security/hof_launder__result__let_annotation_prelude__control            0.1 ok                     ok                         0.5
security/hof_launder__result__record_annotation                          0.1 ok                     pos                        0.3
security/hof_launder__result__record_annotation__control                 0.1 ok                     ok                         0.5
security/hof_let_lambda__effect                                          0.1 -U4001                 -U3003 -U4001 +U3003       manual
security/hof_let_lambda__result                                          0.1 -U4001                 -U4001                     manual
security/hof_let_lambda__result__control                                 0.1 ok                     ok                         0.5
security/hof_list_element__effect                                        0.1 ok                     pos                        0.3
security/hof_list_element__result                                        0.1 -U4001                 -U4001                     manual
security/hof_list_element__result__control                               0.1 ok                     ok                         0.5
security/hof_prelude_lambda__failure__attempt                            0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/hof_prelude_lambda__failure__attempt__control                   0.1 ok                     ok                         0.5
security/hof_prelude_lambda__result__annotated                           0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/hof_prelude_lambda__result__annotated__control                  0.1 ok                     ok                         0.5
security/hof_prelude_lambda__result__captured                            0.1 -U4001                 -U4001                     manual
security/hof_prelude_lambda__result__captured__control                   0.1 ok                     ok                         0.5
security/hof_prelude_lambda__result__inferred                            0.1 -U4001                 -U4001                     manual
security/hof_prelude_lambda__result__inferred__control                   0.1 ok                     ok                         0.5
security/hof_prelude_named__effect                                       0.1 -U3003 -U4002 -U4003   -U3003 -U4001 -U4002 -U4003 +U4001 manual
security/hof_prelude_named__failure                                      0.1 +U3013                 +U3013                     manual
security/hof_prelude_named__result__filter                               0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/hof_prelude_named__result__filter__control                      0.1 ok                     ok                         0.5
security/hof_prelude_named__result__first_where                          0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/hof_prelude_named__result__first_where__control                 0.1 ok                     ok                         0.5
security/hof_prelude_named__result__fold                                 0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/hof_prelude_named__result__fold__control                        0.1 ok                     ok                         0.5
security/hof_prelude_named__result__map                                  0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/hof_prelude_named__result__map__control                         0.1 ok                     ok                         0.5
security/hof_record_field__effect                                        0.1 ok                     ok                         0.5
security/hof_record_field__result                                        0.1 -U4001                 -U4001                     manual
security/hof_record_field__result__control                               0.1 ok                     ok                         0.5
security/hof_returned__effect                                            0.1 ok                     ok                         0.5
security/hof_returned__result                                            0.1 -U4001                 -U4001                     manual
security/hof_returned__result__control                                   0.1 -U4003                 -U4003                     manual
security/hof_rule_350__effect__deep_data                                 0.1 -U4002                 dir                        manual
security/hof_rule_350__effect__deep_data__control                        0.1 ok                     ok                         0.5
security/hof_rule_350__effect__deep_lambda_decides                       0.1 ok                     ok                         0.5
security/hof_rule_350__effect__handler_around                            0.1 -U4002                 -U4002                     manual
security/hof_rule_350__effect__handler_around__control                   0.1 ok                     ok                         0.5
security/hof_rule_350__effect__lambda_after                              0.1 -U4001                 -U4001                     manual
security/hof_rule_350__effect__lambda_after__control                     0.1 ok                     ok                         0.5
security/hof_rule_350__effect__lambda_first                              0.1 -U4001                 -U4001                     manual
security/hof_rule_350__effect__lambda_first__control                     0.1 ok                     ok                         0.5
security/hof_rule_350__effect__lambda_first_callee                       0.1 -U4001                 -U4001                     manual
security/hof_rule_350__effect__lambda_first_callee__control              0.1 ok                     ok                         0.5
security/hof_rule_350__effect__option_callback                           0.1 -U4002                 -U4002                     manual
security/hof_rule_350__effect__option_callback__control                  0.1 ok                     ok                         0.5
security/hof_rule_350__effect__result_callback                           0.1 -U4002                 -U4002                     manual
security/hof_rule_350__effect__result_callback__control                  0.1 ok                     ok                         0.5
security/hof_rule_350__effect__two_params                                0.1 -U4002                 -U4002                     manual
security/hof_rule_350__effect__two_params_unused                         0.1 -U4002                 -U4002                     manual
security/hof_rule_350__effect__with_rebind                               0.1 -U4002                 -U4002                     manual
security/hof_rule_350__effect__with_rebind__control                      0.1 ok                     ok                         0.5
security/hof_rule_350__result__stored_closure                            0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/hof_rule_350__result__stored_closure__control                   0.1 -U4003                 -U4003                     manual
security/hof_run_callee_effect_pure_callback                             0.1 -U4002                 -U4002                     manual
security/hof_run_callee_fail_pure_callback                               0.1 -U4002                 -U4001 -U4002 +U4001       manual
security/hof_run_eff_annotated_lambda                                    0.1 -U4002                 -U4002                     manual
security/hof_run_eff_decision_inside_hof                                 0.1 -U4001                 -U4001                     manual
security/hof_run_eff_generic_callback_value                              0.1 -U4001 -U4002          -U4001 -U4002              manual
security/hof_run_eff_inferred_lambda                                     0.1 -U4001                 -U4001                     manual
security/hof_run_eff_shape_decided                                       0.1 -U4001                 -U4001                     manual
security/hof_run_effect_user_hof                                         0.1 -U4002                 -U4002                     manual
security/hof_run_effect_user_hof_0_2                                     0.2 ok                     ok                         0.5
security/hof_run_fail_user_hof                                           0.1 -U4002                 -U4001 -U4002 +U4001       manual
security/hof_run_fail_user_hof_0_2                                       0.2 ok                     pos                        0.3
security/hof_run_let_annotation_direct                                   0.1 ok                     pos                        0.3
security/hof_run_let_annotation_direct_0_2                               0.2 ok                     pos                        0.3
security/hof_run_mixed_params_lambda                                     0.1 -U4002                 -U4002                     manual
security/hof_run_ok_user_hof_no_decision                                 0.1 ok                     ok                         0.5
security/hof_run_prelude_annotated_lambda                                0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/hof_run_prelude_annotated_lambda_if                             0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/hof_run_prelude_annotated_lambda_parens                         0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/hof_user_calls_prelude__effect                                  0.1 -U4002                 -U4002                     manual
security/hof_user_calls_prelude__effect__control                         0.1 ok                     ok                         0.5
security/hof_user_generic__effect__callback_annotated                    0.1 -U4002                 -U4002                     manual
security/hof_user_generic__effect__callback_annotated__control           0.1 ok                     ok                         0.5
security/hof_user_generic__effect__callback_inferred                     0.1 -U4001                 -U4001                     manual
security/hof_user_generic__effect__callback_inferred__control            0.1 ok                     ok                         0.5
security/hof_user_generic__effect__callback_named                        0.1 -U4002                 -U4002                     manual
security/hof_user_generic__effect__callback_named__control               0.1 ok                     ok                         0.5
security/hof_user_generic__effect__callee_annotated                      0.1 -U4002                 -U4002                     manual
security/hof_user_generic__effect__callee_annotated__control             0.1 ok                     ok                         0.5
security/hof_user_generic__effect__callee_inferred                       0.1 -U4001                 -U4001                     manual
security/hof_user_generic__effect__callee_inferred__control              0.1 ok                     ok                         0.5
security/hof_user_generic__effect__callee_named                          0.1 -U4002                 -U4002                     manual
security/hof_user_generic__effect__callee_named__control                 0.1 ok                     ok                         0.5
security/hof_user_generic__failure__callback_annotated                   0.1 -U4002                 -U3007 -U4001 -U4002 +U3007 +U4001 manual
security/hof_user_generic__failure__callback_inferred                    0.1 -U4001                 -U3007 -U4001 -U4002 +U3007 +U4002 manual
security/hof_user_generic__failure__callback_named                       0.1 -U4002                 -U4001 -U4002 +U4001       manual
security/hof_user_generic__failure__callback_named__control              0.1 ok                     ok                         0.5
security/hof_user_generic__failure__callee_annotated                     0.1 -U4002                 -U4001 -U4002 +U4001       manual
security/hof_user_generic__failure__callee_annotated__control            0.1 ok                     ok                         0.5
security/hof_user_generic__failure__callee_inferred                      0.1 -U4001                 -U4001                     manual
security/hof_user_generic__failure__callee_inferred__control             0.1 ok                     ok                         0.5
security/hof_user_generic__failure__callee_named                         0.1 -U4002                 -U4001 -U4002 +U4001       manual
security/hof_user_generic__failure__callee_named__control                0.1 ok                     ok                         0.5
security/hof_user_generic__result__callback_annotated                    0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/hof_user_generic__result__callback_annotated__control           0.1 -U4003                 -U4003                     manual
security/hof_user_generic__result__callback_inferred                     0.1 -U4001 -U4003          -U4001 -U4003              manual
security/hof_user_generic__result__callback_inferred__control            0.1 -U4003                 -U4003                     manual
security/hof_user_generic__result__callback_named                        0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/hof_user_generic__result__callback_named__control               0.1 -U4003                 -U4003                     manual
security/hof_user_generic_int__effect                                    0.1 -U4002                 dir                        manual
security/hof_user_generic_wrapped__effect__record                        0.1 -U4002                 dir                        manual
security/hof_user_generic_wrapped__effect__record__control               0.1 ok                     ok                         0.5
security/hof_user_generic_wrapped__effect__shape                         0.1 -U4002                 dir                        manual
security/hof_user_nested__effect__callback                               0.1 -U4002                 -U4002                     manual
security/hof_user_nested__effect__callback__control                      0.1 ok                     ok                         0.5
security/hof_user_nested__effect__callee                                 0.1 -U4002                 -U4002                     manual
security/hof_user_nested__effect__callee__control                        0.1 ok                     ok                         0.5
security/hof_user_non_generic__effect                                    0.1 -U4002                 -U4001 -U4002 +U4001       manual
security/hof_user_recursive__effect                                      0.1 -U4002                 -U4002                     manual
security/hof_user_recursive__effect__control                             0.1 ok                     ok                         0.5
security/http_failures                                                   0.2 ok                     dir                        0.3
security/http_labels                                                     0.2 ok                     dir                        0.3
security/if_none_fail_on_secret.una                                      d   ok                     ok                         loose, 0.5, as is
security/if_none_use.una                                                 d   ok                     ok                         loose, 0.5, una fix
security/ifc_tour.una                                                    d   ok                     ok                         loose, 0.5, una fix
security/in_range.una                                                    d   ok                     ok                         loose, 0.5, as is
security/inferred_helper_under_pc.una                                    d   ok                     ok                         loose, 0.5, as is
security/interpolate_field.una                                           d   ok                     ok                         loose, 0.5, as is
security/interpolated_record_fields_core_label                           0.2 ok                     ok                         0.5
security/is_variant.una                                                  d   ok                     ok                         loose, 0.5, as is
security/json_labels                                                     0.2 ok                     pos                        0.3
security/kind_field_label_equality_variants.una                          d   -U4001                 -U4001                     manual
security/kind_field_label_record_equality.una                            d   ok                     ok                         loose, 0.5, una fix
security/kind_field_label_sum_equality.una                               d   ok                     ok                         loose, 0.5, as is
security/kind_invariant_parameter_argument.una                           d   ok                     pos                        dir 0.3
security/kind_invariant_parameter_flow_sites.una                         d   ok                     pos                        dir 0.3
security/kind_invariant_parameter_handler_result.una                     d   ok                     ok                         loose, 0.5, una fix
security/labeled_argument.una                                            d   ok                     ok                         loose, 0.5, as is
security/labeled_function_values.una                                     d   ok                     ok                         loose, 0.5, as is
security/labeled_text_to_console.una                                     d   ok                     ok                         loose, 0.5, as is
security/lambda_capture.una                                              d   ok                     ok                         loose, 0.5, una fix
security/lambda_chosen_by_secret.una                                     d   ok                     ok                         loose, 0.5, una fix
security/len_of_secret.una                                               d   ok                     ok                         loose, 0.5, as is
security/list_element.una                                                d   ok                     ok                         loose, 0.5, as is
security/loop_label_elements_accepted                                    0.2 ok                     ok                         0.5
security/loop_label_elements_rejected                                    0.2 ok                     ok                         0.5
security/loop_label_length_accepted                                      0.2 ok                     ok                         0.5
security/loop_label_length_rejected                                      0.2 ok                     ok                         0.5
security/main_failure_payload.una                                        d   ok                     +U7001                     dir 0.3
security/map_channels                                                    0.2 ok                     ok                         0.5
security/memory_edit_labels                                              0.2 ok                     ok                         0.5
security/memory_update_under_pc                                          0.2 ok                     ok                         0.5
security/n39_hmac_internal_key_capped_0_1                                0.1 ok                     ok                         0.5
security/n39_ok_public_path_content_internal_0_1                         0.1 ok                     ok                         0.5
security/n39_read_internal_path_capped_0_1                               0.1 ok                     pos                        0.3
security/n39_write_path_attempt_branch_0_1                               0.1 ok                     ok                         0.5
security/n39_write_path_error_payload_0_1                                0.1 ok                     ok                         0.5
security/n39_write_path_fail_0_1                                         0.1 ok                     ok                         0.5
security/n39_write_path_pass_0_1                                         0.1 ok                     ok                         0.5
security/n39_write_path_use_into_public_0_1                              0.1 ok                     ok                         0.5
security/nested_if_block.una                                             d   ok                     ok                         loose, 0.5, as is
security/op_argument_bound_lambda.una                                    d   ok                     ok                         loose, 0.5, una fix
security/op_argument_fn_components.una                                   d   ok                     ok                         loose, 0.5, as is
security/op_argument_inline_lambda.una                                   d   ok                     ok                         loose, 0.5, as is
security/op_argument_sites.una                                           d   ok                     ok                         loose, 0.5, una fix
security/op_argument_variance.una                                        d   ok                     ok                         loose, 0.5, una fix
security/op_sink_covariant                                               0.1 ok                     ok                         0.5
security/operation_under_secret_pc.una                                   d   ok                     ok                         loose, 0.5, as is
security/option_payload.una                                              d   ok                     ok                         loose, 0.5, as is
security/pattern_bind_field.una                                          d   ok                     ok                         loose, 0.5, as is
security/policy_as_value                                                 0.1 ok                     ok                         0.5
security/policy_method_call                                              0.1 ok                     ok                         0.5
security/policy_move_trusted_both                                        0.1 ok                     ok                         0.5
security/policy_outside_trusted.una                                      d   ok                     ok                         loose, 0.5, as is
security/policy_under_pc                                                 0.1 ok                     ok                         0.5
security/prelude_contains.una                                            d   ok                     ok                         loose, 0.5, una fix
security/prelude_option_result_list_labels.una                           d   ok                     ok                         loose, 0.5, as is
security/prelude_result_labels.una                                       d   ok                     ok                         loose, 0.5, as is
security/print_secret_field                                              0.2 ok                     ok                         0.5
security/public_via                                                      0.1 ok                     ok                         0.5
security/record_field.una                                                d   ok                     ok                         loose, 0.5, as is
security/record_secret_field_read.una                                    d   ok                     ok                         loose, 0.5, as is
security/recursive_kind_labels                                           0.2 ok                     ok                         0.5
security/s14_generic_writer                                              0.2 ok                     ok                         0.5
security/s14_loop_bound_writer                                           0.2 ok                     ok                         0.5
security/s14_ok_count_public                                             0.2 ok                     ok                         0.5
security/s14_ok_failing_writer                                           0.2 ok                     ok                         0.5
security/s14_ok_helper_public_call                                       0.2 ok                     ok                         0.5
security/s14_ok_public_writes                                            0.2 ok                     ok                         0.5
security/s14_ok_public_writes_0_1                                        0.1 ok                     ok                         0.5
security/s14_ok_write_from_example                                       0.2 ok                     ok                         0.5
security/s14_ok_write_in_do_line                                         0.2 ok                     ok                         0.5
security/s14_read_before_write                                           0.2 ok                     ok                         0.5
security/s14_read_module_first                                           0.2 ok                     ok                         0.5
security/s14_secret_write_rejected                                       0.2 ok                     pos                        0.3
security/s14_write_in_handler                                            0.2 ok                     ok                         0.5
security/s14_write_in_lambda                                             0.2 ok                     ok                         0.5
security/s14_write_in_recursion                                          0.2 ok                     ok                         0.5
security/s14_write_in_together                                           0.2 ok                     ok                         0.5
security/s14_write_in_via                                                0.2 ok                     ok                         0.5
security/s14_write_then_count                                            0.2 ok                     ok                         0.5
security/s14_write_then_count_0_1                                        0.1 ok                     ok                         0.5
security/s14_write_then_read                                             0.2 ok                     ok                         0.5
security/s14_write_then_read_0_1                                         0.1 ok                     ok                         0.5
security/s14_write_under_condition                                       0.2 ok                     ok                         0.5
security/s14_write_under_condition_0_1                                   0.1 ok                     ok                         0.5
security/s14_writer_as_value                                             0.2 ok                     ok                         0.5
security/s15_http_body_pass                                              0.2 ok                     ok                         0.5
security/s15_http_header_value_pass                                      0.2 ok                     ok                         0.5
security/s15_ok_http_attempt                                             0.2 ok                     ok                         0.5
security/s17_checked_reads_secret                                        0.2 ok                     +U0103                     0.3
security/s17_checked_reads_secret_0_1                                    0.1 ok                     +U0103                     0.3
security/s17_ok_checked_public_reads                                     0.2 ok                     ok                         0.5
security/s17_ok_checked_public_reads_0_1                                 0.1 ok                     ok                         0.5
security/s18_ok_via_failure_public_to                                    0.2 ok                     ok                         0.5
security/s18_ok_via_failure_public_to_0_1                                0.1 ok                     ok                         0.5
security/s18_policy_failure_public_via                                   0.2 ok                     ok                         0.5
security/s18_policy_failure_public_via_0_1                               0.1 ok                     ok                         0.5
security/s18_via_failure_internal_to                                     0.2 ok                     ok                         0.5
security/s18_via_failure_internal_to_0_1                                 0.1 ok                     ok                         0.5
security/s28_constant_text_ok                                            0.2 ok                     ok                         0.5
security/s28_interpolation_is_01                                         0.1 ok                     pos                        0.3
security/s28_interpolation_is_02                                         0.2 ok                     pos                        0.3
security/s28_interpolation_nested_payload                                0.2 ok                     ok                         0.5
security/s28_interpolation_public_value                                  0.2 ok                     ok                         0.5
security/s28_interpolation_when_01                                       0.1 ok                     ok                         0.5
security/s28_interpolation_when_02                                       0.2 ok                     ok                         0.5
security/secret_fn_param_call.una                                        d   ok                     ok                         loose, 0.5, as is
security/secret_fn_param_passed_on                                       0.2 ok                     ok                         0.5
security/secret_fn_shapes_ok                                             0.2 ok                     +U7001                     0.3
security/secret_fn_through_edit                                          0.2 ok                     ok                         0.5
security/secret_fn_through_prelude                                       0.2 ok                     ok                         0.5
security/secret_fn_through_tasks                                         0.2 ok                     pos                        0.3
security/secret_fn_through_user_of                                       0.2 ok                     +U7001                     0.3
security/secret_fn_value_effect.una                                      d   ok                     pos                        dir 0.3
security/secret_function_passed_for_of                                   0.2 ok                     ok                         0.5
security/secret_of_param_called                                          0.2 ok                     pos                        0.3
security/sort_result_list_label                                          0.2 ok                     ok                         0.5
security/structural_prelude_labels.una                                   d   ok                     ok                         loose, 0.5, as is
security/structural_prelude_leaks.una                                    d   pos                    pos                        manual
security/sweep_flow_arg_call.una                                         d   ok                     +U7001                     dir 0.3
security/sweep_flow_arg_field.una                                        d   ok                     +U7001                     dir 0.3
security/sweep_flow_arg_fnvalue.una                                      d   ok                     +U7001                     dir 0.3
security/sweep_flow_arg_generic.una                                      d   ok                     +U7001                     dir 0.3
security/sweep_flow_arg_lambda.una                                       d   ok                     +U7001                     dir 0.3
security/sweep_flow_arg_policy                                           0.1 ok                     dir                        0.3
security/sweep_flow_arg_via                                              0.1 ok                     dir                        0.3
security/sweep_flow_field_call.una                                       d   ok                     +U7001                     dir 0.3
security/sweep_flow_field_field.una                                      d   ok                     +U7001                     dir 0.3
security/sweep_flow_field_fnvalue.una                                    d   ok                     +U7001                     dir 0.3
security/sweep_flow_field_generic.una                                    d   ok                     +U7001                     dir 0.3
security/sweep_flow_field_lambda.una                                     d   ok                     +U7001                     dir 0.3
security/sweep_flow_field_policy                                         0.1 ok                     dir                        0.3
security/sweep_flow_field_via                                            0.1 ok                     dir                        0.3
security/sweep_flow_handler_call.una                                     d   ok                     +U7001                     dir 0.3
security/sweep_flow_handler_field.una                                    d   ok                     +U7001                     dir 0.3
security/sweep_flow_handler_fnvalue.una                                  d   ok                     +U7001                     dir 0.3
security/sweep_flow_handler_generic.una                                  d   ok                     +U7001                     dir 0.3
security/sweep_flow_handler_lambda.una                                   d   ok                     +U7001                     dir 0.3
security/sweep_flow_handler_policy                                       0.1 ok                     pos                        0.3
security/sweep_flow_handler_via                                          0.1 ok                     pos                        0.3
security/sweep_flow_join_call.una                                        d   ok                     +U7001                     dir 0.3
security/sweep_flow_join_field.una                                       d   ok                     +U7001                     dir 0.3
security/sweep_flow_join_fnvalue.una                                     d   ok                     +U7001                     dir 0.3
security/sweep_flow_join_generic.una                                     d   ok                     +U7001                     dir 0.3
security/sweep_flow_join_lambda.una                                      d   ok                     +U7001                     dir 0.3
security/sweep_flow_join_policy                                          0.1 ok                     dir                        0.3
security/sweep_flow_join_via                                             0.1 ok                     dir                        0.3
security/sweep_flow_lambda_call.una                                      d   ok                     +U7001                     dir 0.3
security/sweep_flow_lambda_field.una                                     d   ok                     +U7001                     dir 0.3
security/sweep_flow_lambda_fnvalue.una                                   d   ok                     +U7001                     dir 0.3
security/sweep_flow_lambda_generic.una                                   d   ok                     +U7001                     dir 0.3
security/sweep_flow_lambda_lambda.una                                    d   ok                     +U7001                     dir 0.3
security/sweep_flow_lambda_policy                                        0.1 ok                     dir                        0.3
security/sweep_flow_lambda_via                                           0.1 ok                     dir                        0.3
security/sweep_flow_let_call.una                                         d   ok                     +U7001                     dir 0.3
security/sweep_flow_let_field.una                                        d   ok                     +U7001                     dir 0.3
security/sweep_flow_let_fnvalue.una                                      d   ok                     +U7001                     dir 0.3
security/sweep_flow_let_generic.una                                      d   ok                     +U7001                     dir 0.3
security/sweep_flow_let_lambda.una                                       d   ok                     +U7001                     dir 0.3
security/sweep_flow_let_policy                                           0.1 ok                     dir                        0.3
security/sweep_flow_let_via                                              0.1 ok                     dir                        0.3
security/sweep_flow_list_call.una                                        d   ok                     +U7001                     dir 0.3
security/sweep_flow_list_field.una                                       d   ok                     +U7001                     dir 0.3
security/sweep_flow_list_fnvalue.una                                     d   ok                     +U7001                     dir 0.3
security/sweep_flow_list_generic.una                                     d   ok                     +U7001                     dir 0.3
security/sweep_flow_list_lambda.una                                      d   ok                     +U7001                     dir 0.3
security/sweep_flow_list_policy                                          0.1 ok                     dir                        0.3
security/sweep_flow_list_via                                             0.1 ok                     dir                        0.3
security/sweep_flow_oparg_call.una                                       d   ok                     +U7001                     dir 0.3
security/sweep_flow_oparg_field.una                                      d   ok                     +U7001                     dir 0.3
security/sweep_flow_oparg_fnvalue.una                                    d   ok                     +U7001                     dir 0.3
security/sweep_flow_oparg_generic.una                                    d   ok                     +U7001                     dir 0.3
security/sweep_flow_oparg_lambda.una                                     d   ok                     +U7001                     dir 0.3
security/sweep_flow_oparg_policy                                         0.1 ok                     pos                        0.3
security/sweep_flow_oparg_via                                            0.1 ok                     pos                        0.3
security/sweep_flow_return_call.una                                      d   ok                     +U7001                     dir 0.3
security/sweep_flow_return_field.una                                     d   ok                     +U7001                     dir 0.3
security/sweep_flow_return_fnvalue.una                                   d   ok                     +U7001                     dir 0.3
security/sweep_flow_return_generic.una                                   d   ok                     +U7001                     dir 0.3
security/sweep_flow_return_lambda.una                                    d   ok                     +U7001                     dir 0.3
security/sweep_flow_return_policy                                        0.1 ok                     dir                        0.3
security/sweep_flow_return_via                                           0.1 ok                     dir                        0.3
security/sweep_label_fnfield_cond.una                                    d   ok                     ok                         loose, 0.5, as is
security/sweep_label_fnfield_eq.una                                      d   ok                     ok                         loose, 0.5, as is
security/sweep_label_fnfield_fnvalue.una                                 d   ok                     ok                         loose, 0.5, una fix
security/sweep_label_fnfield_generic.una                                 d   ok                     ok                         loose, 0.5, as is
security/sweep_label_fnfield_handler.una                                 d   ok                     ok                         loose, 0.5, una fix
security/sweep_label_fnfield_interp.una                                  d   ok                     ok                         loose, 0.5, as is
security/sweep_label_fnfield_order.una                                   d   ok                     ok                         loose, 0.5, as is
security/sweep_label_fnfield_prelude.una                                 d   ok                     ok                         loose, 0.5, una fix
security/sweep_label_fnfield_sink.una                                    d   ok                     ok                         loose, 0.5, as is
security/sweep_label_fnvalue_cond.una                                    d   ok                     ok                         loose, 0.5, una fix
security/sweep_label_fnvalue_eq.una                                      d   ok                     ok                         loose, 0.5, una fix
security/sweep_label_fnvalue_fnvalue.una                                 d   ok                     ok                         loose, 0.5, una fix
security/sweep_label_fnvalue_generic.una                                 d   ok                     ok                         loose, 0.5, una fix
security/sweep_label_fnvalue_handler.una                                 d   ok                     ok                         loose, 0.5, as is
security/sweep_label_fnvalue_interp.una                                  d   ok                     ok                         loose, 0.5, una fix
security/sweep_label_fnvalue_order.una                                   d   ok                     ok                         loose, 0.5, una fix
security/sweep_label_fnvalue_prelude.una                                 d   ok                     ok                         loose, 0.5, una fix
security/sweep_label_fnvalue_sink.una                                    d   ok                     ok                         loose, 0.5, una fix
security/sweep_label_generic_cond.una                                    d   ok                     ok                         loose, 0.5, as is
security/sweep_label_generic_eq.una                                      d   ok                     ok                         loose, 0.5, as is
security/sweep_label_generic_fn_value_sites.una                          d   -U4001                 -U4001 +U4001              manual
security/sweep_label_generic_fnvalue.una                                 d   ok                     ok                         loose, 0.5, una fix
security/sweep_label_generic_generic.una                                 d   -U4001                 -U4001                     manual
security/sweep_label_generic_handler.una                                 d   ok                     ok                         loose, 0.5, una fix
security/sweep_label_generic_interp.una                                  d   ok                     ok                         loose, 0.5, as is
security/sweep_label_generic_order.una                                   d   ok                     ok                         loose, 0.5, as is
security/sweep_label_generic_prelude.una                                 d   ok                     ok                         loose, 0.5, as is
security/sweep_label_generic_sink.una                                    d   ok                     ok                         loose, 0.5, as is
security/sweep_label_nested_cond.una                                     d   ok                     +U7001                     dir 0.3
security/sweep_label_nested_eq.una                                       d   ok                     ok                         loose, 0.5, as is
security/sweep_label_nested_fnvalue.una                                  d   ok                     ok                         loose, 0.5, una fix
security/sweep_label_nested_generic.una                                  d   -U4001                 +U7001                     manual
security/sweep_label_nested_handler.una                                  d   ok                     ok                         loose, 0.5, una fix
security/sweep_label_nested_interp.una                                   d   ok                     ok                         loose, 0.5, as is
security/sweep_label_nested_order.una                                    d   ok                     ok                         loose, 0.5, as is
security/sweep_label_nested_prelude.una                                  d   ok                     +U7001                     dir 0.3
security/sweep_label_nested_sink.una                                     d   ok                     ok                         loose, 0.5, as is
security/sweep_label_record_cond.una                                     d   ok                     ok                         loose, 0.5, as is
security/sweep_label_record_eq.una                                       d   ok                     ok                         loose, 0.5, as is
security/sweep_label_record_fnvalue.una                                  d   ok                     ok                         loose, 0.5, una fix
security/sweep_label_record_generic.una                                  d   -U4001                 -U4001                     manual
security/sweep_label_record_handler.una                                  d   ok                     ok                         loose, 0.5, una fix
security/sweep_label_record_interp.una                                   d   ok                     ok                         loose, 0.5, as is
security/sweep_label_record_order.una                                    d   ok                     ok                         loose, 0.5, as is
security/sweep_label_record_prelude.una                                  d   ok                     ok                         loose, 0.5, as is
security/sweep_label_record_sink.una                                     d   ok                     ok                         loose, 0.5, as is
security/sweep_label_recursive_kinds.una                                 d   ok                     ok                         loose, 0.5, as is
security/sweep_label_sum_cond.una                                        d   ok                     ok                         loose, 0.5, as is
security/sweep_label_sum_eq.una                                          d   ok                     ok                         loose, 0.5, as is
security/sweep_label_sum_fnvalue.una                                     d   ok                     ok                         loose, 0.5, una fix
security/sweep_label_sum_generic.una                                     d   -U4001                 -U4001                     manual
security/sweep_label_sum_handler.una                                     d   ok                     ok                         loose, 0.5, una fix
security/sweep_label_sum_interp.una                                      d   ok                     ok                         loose, 0.5, as is
security/sweep_label_sum_order.una                                       d   ok                     ok                         loose, 0.5, as is
security/sweep_label_sum_prelude.una                                     d   ok                     ok                         loose, 0.5, as is
security/sweep_label_sum_sink.una                                        d   ok                     ok                         loose, 0.5, as is
security/sweep_variance_box_argument.una                                 d   ok                     ok                         loose, 0.5, as is
security/sweep_variance_box_element.una                                  d   ok                     ok                         loose, 0.5, una fix
security/sweep_variance_box_field.una                                    d   ok                     ok                         loose, 0.5, as is
security/sweep_variance_box_handler.una                                  d   ok                     ok                         loose, 0.5, as is
security/sweep_variance_box_join.una                                     d   ok                     ok                         loose, 0.5, una fix
security/sweep_variance_box_lambda.una                                   d   ok                     pos                        dir 0.3
security/sweep_variance_box_let.una                                      d   ok                     pos                        dir 0.3
security/sweep_variance_box_op_argument.una                              d   ok                     ok                         loose, 0.5, as is
security/sweep_variance_box_return.una                                   d   ok                     ok                         loose, 0.5, as is
security/sweep_variance_fn_argument.una                                  d   ok                     ok                         loose, 0.5, as is
security/sweep_variance_fn_element.una                                   d   ok                     ok                         loose, 0.5, una fix
security/sweep_variance_fn_field.una                                     d   ok                     ok                         loose, 0.5, as is
security/sweep_variance_fn_handler.una                                   d   ok                     ok                         loose, 0.5, as is
security/sweep_variance_fn_join.una                                      d   ok                     ok                         loose, 0.5, una fix
security/sweep_variance_fn_lambda.una                                    d   ok                     pos                        dir 0.3
security/sweep_variance_fn_let.una                                       d   ok                     pos                        dir 0.3
security/sweep_variance_fn_op_argument.una                               d   ok                     ok                         loose, 0.5, as is
security/sweep_variance_fn_return.una                                    d   ok                     ok                         loose, 0.5, as is
security/sweep_variance_generic_body.una                                 d   +U3006                 +U3006                     manual
security/sweep_variance_list_argument.una                                d   ok                     ok                         loose, 0.5, as is
security/sweep_variance_list_element.una                                 d   ok                     ok                         loose, 0.5, una fix
security/sweep_variance_list_field.una                                   d   ok                     ok                         loose, 0.5, as is
security/sweep_variance_list_handler.una                                 d   ok                     ok                         loose, 0.5, as is
security/sweep_variance_list_join.una                                    d   ok                     ok                         loose, 0.5, una fix
security/sweep_variance_list_lambda.una                                  d   ok                     pos                        dir 0.3
security/sweep_variance_list_let.una                                     d   ok                     pos                        dir 0.3
security/sweep_variance_list_op_argument.una                             d   ok                     ok                         loose, 0.5, as is
security/sweep_variance_list_return.una                                  d   ok                     ok                         loose, 0.5, as is
security/sweep_variance_option_argument.una                              d   ok                     ok                         loose, 0.5, as is
security/sweep_variance_option_element.una                               d   ok                     ok                         loose, 0.5, una fix
security/sweep_variance_option_field.una                                 d   ok                     ok                         loose, 0.5, as is
security/sweep_variance_option_handler.una                               d   ok                     ok                         loose, 0.5, as is
security/sweep_variance_option_join.una                                  d   ok                     ok                         loose, 0.5, una fix
security/sweep_variance_option_lambda.una                                d   ok                     pos                        dir 0.3
security/sweep_variance_option_let.una                                   d   ok                     pos                        dir 0.3
security/sweep_variance_option_op_argument.una                           d   ok                     ok                         loose, 0.5, as is
security/sweep_variance_option_return.una                                d   ok                     ok                         loose, 0.5, as is
security/sweep_variance_result_argument.una                              d   ok                     ok                         loose, 0.5, as is
security/sweep_variance_result_element.una                               d   ok                     +U7001                     dir 0.3
security/sweep_variance_result_field.una                                 d   ok                     ok                         loose, 0.5, as is
security/sweep_variance_result_handler.una                               d   ok                     ok                         loose, 0.5, as is
security/sweep_variance_result_join.una                                  d   ok                     +U7001                     dir 0.3
security/sweep_variance_result_lambda.una                                d   ok                     pos                        dir 0.3
security/sweep_variance_result_let.una                                   d   ok                     pos                        dir 0.3
security/sweep_variance_result_op_argument.una                           d   ok                     ok                         loose, 0.5, as is
security/sweep_variance_result_return.una                                d   ok                     ok                         loose, 0.5, as is
security/sweep_variance_sink_argument.una                                d   ok                     ok                         loose, 0.5, as is
security/sweep_variance_sink_element.una                                 d   ok                     pos                        dir 0.3
security/sweep_variance_sink_field.una                                   d   ok                     ok                         loose, 0.5, as is
security/sweep_variance_sink_handler.una                                 d   ok                     ok                         loose, 0.5, as is
security/sweep_variance_sink_join.una                                    d   ok                     pos                        dir 0.3
security/sweep_variance_sink_lambda.una                                  d   ok                     pos                        dir 0.3
security/sweep_variance_sink_let.una                                     d   ok                     pos                        dir 0.3
security/sweep_variance_sink_op_argument.una                             d   ok                     ok                         loose, 0.5, as is
security/sweep_variance_sink_return.una                                  d   ok                     ok                         loose, 0.5, as is
security/tapp_decision_by_generic_eq_0_1                                 0.1 -U4001                 -U4001                     manual
security/tapp_filter_callback_0_1                                        0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/tapp_first_where_0_1                                            0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/tapp_fold_lambda_calls_k_0_1                                    0.1 -U4001                 -U4001 +U4001              manual
security/tapp_fold_named_step_0_1                                        0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/tapp_list_of_functions_0_1                                      0.1 -U4001                 -U4001                     manual
security/tapp_map_callback_0_1                                           0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/tapp_ok_map_pass_through_0_1                                    0.1 ok                     ok                         0.5
security/tapp_ok_record_pass_through_0_1                                 0.1 ok                     ok                         0.5
security/tapp_partial_lambda_0_1                                         0.1 -U4001                 -U4001                     manual
security/tapp_record_field_function_0_1                                  0.1 -U4001                 -U4001                     manual
security/tapp_returned_function_0_1                                      0.1 -U4001                 -U4001                     manual
security/tapp_run_filter_callback_0_1                                    0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/tapp_run_first_where_0_1                                        0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/tapp_run_fold_named_step_0_1                                    0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/tapp_run_map_callback_0_1                                       0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/tapp_through_generic_helper_0_1                                 0.1 -U4003                 -U4001 -U4003 +U4001       manual
security/text_failures                                                   0.2 ok                     pos                        0.3
security/text_labels                                                     0.2 ok                     ok                         0.5
security/together_labels                                                 0.2 ok                     pos                        0.3
security/trusted_header_only                                             0.1 ok                     ok                         0.5
security/trusted_other_code                                              0.1 ok                     ok                         0.5
security/trusted_toml_only                                               0.1 ok                     dir                        0.3
security/undeclared_category.una                                         d   ok                     ok                         loose, 0.5, as is
security/unit_channel.una                                                d   ok                     ok                         loose, 0.5, una fix
security/via_as_value                                                    0.1 ok                     ok                         0.5
security/via_called_directly                                             0.1 ok                     ok                         0.5
security/via_called_inside_trusted                                       0.1 ok                     ok                         0.5
security/via_exemption_body_only                                         0.2 ok                     ok                         0.5
security/via_hmac_after_checked                                          0.2 ok                     ok                         0.5
security/via_hmac_events_shape                                           0.2 ok                     ok                         0.5
security/via_hmac_failing_lambda                                         0.2 ok                     ok                         0.5
security/via_hmac_handler_delegates                                      0.2 ok                     ok                         0.5
security/via_hmac_handler_forwards                                       0.2 ok                     ok                         0.5
security/via_hmac_handler_in_comment                                     0.2 ok                     ok                         0.5
security/via_hmac_handler_in_with                                        0.2 ok                     ok                         0.5
security/via_hmac_interpolated_key                                       0.2 ok                     ok                         0.5
security/via_hmac_method_call                                            0.2 ok                     ok                         0.5
security/via_hmac_nested_policy                                          0.2 ok                     ok                         0.5
security/via_hmac_only_public_failure                                    0.2 ok                     ok                         0.5
security/via_hmac_payload_variant                                        0.2 ok                     ok                         0.5
security/via_hmac_second_handler                                         0.2 ok                     ok                         0.5
security/via_hmac_under_branch                                           0.2 ok                     ok                         0.5
security/via_hmac_with_in_body                                           0.2 ok                     ok                         0.5
security/via_hmac_with_user_call                                         0.2 ok                     ok                         0.5
security/via_of_another_type                                             0.1 ok                     ok                         0.5
security/via_other_module                                                0.1 ok                     ok                         0.5
security/via_other_refined_kind                                          0.1 ok                     ok                         0.5
security/via_param_refined                                               0.1 ok                     ok                         0.5
security/via_requires                                                    0.1 ok                     ok                         0.5
security/via_result_refined                                              0.1 ok                     ok                         0.5
security/via_types_match_exactly                                         0.1 ok                     ok                         0.5
security/when_on_labeled_scrutinee_core_label                            0.2 ok                     ok                         0.5
security/when_option.una                                                 d   ok                     ok                         loose, 0.5, as is
security/when_secret_sum.una                                             d   ok                     ok                         loose, 0.5, as is
syntax/bare_stop_before_0_4_edition_0_2                                  0.2 ok                     -U1001                     0.3
syntax/bidi_control_in_comment.una                                       d   ok                     ok                         loose, 0.5, as is
syntax/bidi_escape_in_text.una                                           d   ok                     ok                         loose, 0.5, as is
syntax/block_ending_with_let.una                                         d   ok                     +U7007                     dir 0.3
syntax/byte_order_mark.una                                               d   ok                     ok                         loose, 0.5, as is
syntax/canonical_clause_order.una                                        d   ok                     ok                         loose, 0.5, una fix
syntax/chained_comparison.una                                            d   ok                     ok                         loose, 0.5, as is
syntax/clause_out_of_order.una                                           d   ok                     ok                         loose, 0.5, as is
syntax/constraint_in_0_1                                                 0.1 -U0101                 -U0101                     retire
syntax/constraint_on_kind                                                0.2 ok                     ok                         0.5
syntax/contextual_keywords_as_names.una                                  d   ok                     ok                         loose, 0.5, as is
syntax/control_character_in_text.una                                     d   ok                     ok                         loose, 0.5, as is
syntax/dedent_to_unknown_level.una                                       d   ok                     ok                         loose, 0.5, as is
syntax/effect_clauses_in_0_1                                             0.1 -U0101                 -U0101                     retire
syntax/for_loop_in_0_1                                                   0.1 -U0101                 -U0101                     retire
syntax/gives_before_0_3                                                  0.2 -U0103                 -U0103                     manual
syntax/gives_before_0_3_erased                                           0.2 ok                     ok                         0.5
syntax/gives_in_0_1                                                      0.1 -U0103                 -U0103                     retire
syntax/gives_in_0_1_erased                                               0.1 ok                     ok                         0.5
syntax/grammar_tour.una                                                  d   ok                     ok                         loose, 0.5, una fix
syntax/guard_without_fail_not_rewritten.una                              d   ok                     ok                         loose, 0.5, as is
syntax/handling_clause_moved                                             0.2 ok                     ok                         0.5
syntax/handling_clause_on_its_line_repair                                0.2 ok                     +U7007                     0.3
syntax/handling_clause_out_of_order.una                                  d   ok                     +U7007                     dir 0.3
syntax/handling_on_the_same_line                                         0.2 ok                     +U7007                     0.3
syntax/indentation_not_a_multiple_of_two.una                             d   ok                     ok                         loose, 0.5, as is
syntax/indentation_two_levels_deeper.una                                 d   ok                     ok                         loose, 0.5, as is
syntax/integer_doubled_underscore.una                                    d   ok                     ok                         loose, 0.5, as is
syntax/integer_leading_zero.una                                          d   ok                     ok                         loose, 0.5, as is
syntax/integer_trailing_underscore.una                                   d   ok                     ok                         loose, 0.5, as is
syntax/interpolation.una                                                 d   ok                     ok                         loose, 0.5, as is
syntax/invalid_character.una                                             d   ok                     ok                         loose, 0.5, as is
syntax/invalid_unicode_escapes.una                                       d   ok                     ok                         loose, 0.5, as is
syntax/invalid_utf8.una                                                  d   ok                     ok                         loose, 0.5, as is
syntax/keyword_as_name.una                                               d   ok                     ok                         loose, 0.5, as is
syntax/literal_pattern.una                                               d   ok                     ok                         loose, 0.5, as is
syntax/literal_pattern_repaired.una                                      d   ok                     ok                         loose, 0.5, as is
syntax/lone_carriage_return.una                                          d   ok                     ok                         loose, 0.5, as is
syntax/memory_words_in_0_1                                               0.1 -U0101 -U0103 +U0101 +U0103 -U0101 -U0103 +U0101 +U0103 retire
syntax/memory_words_in_0_2                                               0.2 ok                     +U7007                     0.3
syntax/missing_arrow.una                                                 d   ok                     ok                         loose, 0.5, as is
syntax/nested_blocks.una                                                 d   ok                     ok                         loose, 0.5, una fix
syntax/nested_pattern.una                                                d   ok                     ok                         loose, 0.5, as is
syntax/non_ascii_identifier.una                                          d   ok                     ok                         loose, 0.5, as is
syntax/non_ascii_in_text_and_comments.una                                d   ok                     ok                         loose, 0.5, as is
syntax/operation_clause_out_of_order.una                                 d   ok                     ok                         loose, 0.5, as is
syntax/recovery_per_declaration.una                                      d   ok                     ok                         loose, 0.5, as is
syntax/repeated_derived_from.una                                         d   ok                     ok                         loose, 0.5, as is
syntax/repeated_fails.una                                                d   ok                     ok                         loose, 0.5, as is
syntax/repeated_if_error.una                                             d   ok                     +U7007                     dir 0.3
syntax/repeated_operation_accepts.una                                    d   ok                     ok                         loose, 0.5, as is
syntax/reserved_keyword_as_name.una                                      d   ok                     ok                         loose, 0.5, as is
syntax/reserved_keyword_return.una                                       d   ok                     ok                         loose, 0.5, as is
syntax/reserved_result_as_binding.una                                    d   ok                     +U7007                     dir 0.3
syntax/reserved_result_renamed.una                                       d   ok                     ok                         loose, 0.5, una fix
syntax/tab_after_spaces_in_indentation.una                               d   ok                     ok                         loose, 0.5, as is
syntax/tab_in_indentation.una                                            d   ok                     ok                         loose, 0.5, as is
syntax/tab_in_text_and_comment.una                                       d   ok                     ok                         loose, 0.5, as is
syntax/text_inside_interpolation.una                                     d   ok                     ok                         loose, 0.5, as is
syntax/text_literals.una                                                 d   ok                     ok                         loose, 0.5, as is
syntax/together_as_expression                                            0.2 ok                     +U7007                     0.3
syntax/together_for_forms                                                0.2 ok                     ok                         0.5
syntax/together_for_handled_body                                         0.2 ok                     ok                         0.5
syntax/together_for_misplaced                                            0.2 ok                     ok                         0.5
syntax/together_in_0_1                                                   0.1 -U0103                 -U0103                     retire
syntax/together_last_line                                                0.2 ok                     +U7007                     0.3
syntax/unclosed_parenthesis.una                                          d   ok                     ok                         loose, 0.5, as is
syntax/unescaped_brace_in_text.una                                       d   ok                     ok                         loose, 0.5, as is
syntax/unescaped_braces_in_text.una                                      d   ok                     ok                         loose, 0.5, as is
syntax/unknown_escape.una                                                d   ok                     ok                         loose, 0.5, as is
syntax/unmatched_closing_bracket.una                                     d   ok                     ok                         loose, 0.5, as is
syntax/unterminated_interpolation.una                                    d   ok                     ok                         loose, 0.5, as is
syntax/unterminated_text.una                                             d   ok                     ok                         loose, 0.5, as is
syntax/unterminated_text_at_end_of_file.una                              d   ok                     ok                         loose, 0.5, as is
types/alias_effectful_fn.una                                             d   ok                     ok                         loose, 0.5, as is
types/alias_effectful_fn_rules.una                                       d   ok                     ok                         loose, 0.5, as is
types/arm_after_else.una                                                 d   ok                     ok                         loose, 0.5, as is
types/call_in_requires.una                                               d   ok                     ok                         loose, 0.5, as is
types/call_labels_ok.una                                                 d   ok                     ok                         loose, 0.5, as is
types/constraint_escapes                                                 0.2 ok                     pos                        0.3
types/constraint_known_ok                                                0.2 ok                     ok                         0.5
types/constraint_rules                                                   0.2 ok                     pos                        0.3
types/constraint_tour                                                    0.2 ok                     ok                         0.5
types/constraint_unknown                                                 0.2 ok                     ok                         0.5
types/duplicate_argument.una                                             d   ok                     ok                         loose, 0.5, as is
types/effect_polymorphism_in_0_1                                         0.1 -U3004                 -U3004                     retire
types/effect_polymorphism_rules                                          0.2 ok                     pos                        0.3
types/effect_polymorphism_tour                                           0.2 ok                     ok                         0.5
types/error_outside_handling.una                                         d   ok                     ok                         loose, 0.5, as is
types/expect_fails_after_attempt.una                                     d   ok                     ok                         loose, 0.5, una fix
types/expect_fails_after_do_that_cannot_fail.una                         d   ok                     ok                         loose, 0.5, una fix
types/expect_fails_in_do_kind.una                                        d   ok                     ok                         loose, 0.5, una fix
types/expect_fails_outside_do_kind.una                                   d   ok                     ok                         loose, 0.5, una fix
types/failing_opaque_predicate.una                                       d   ok                     ok                         loose, 0.5, as is
types/first_argument_binds_first_parameter.una                           d   ok                     ok                         loose, 0.5, una fix
types/fixed_literal_constructor_rules                                    0.2 ok                     ok                         0.5
types/fixed_literal_constructors                                         0.2 ok                     ok                         0.5
types/fixed_width_clauses                                                0.2 ok                     ok                         0.5
types/fixed_width_edition_01.una                                         d   +U1002 +U2001          +U1002 +U2001              manual
types/fixed_width_literals                                               0.2 ok                     ok                         0.5
types/fixed_width_methods                                                0.2 ok                     ok                         0.5
types/fixed_width_mixed                                                  0.2 ok                     ok                         0.5
types/fixed_width_names                                                  0.2 ok                     ok                         0.5
types/fixed_width_ranges                                                 0.2 ok                     ok                         0.5
types/float_literal_edition_0_1                                          0.1 +U2001                 +U2001                     retire
types/float_literal_edition_0_2                                          0.2 -U0101                 -U0101                     retire
types/float_literal_edition_0_2_erased                                   0.2 ok                     ok                         0.5
types/float_names_edition_0_2                                            0.2 +U1002                 +U1002                     retire
types/float_to_f64_edition_0_2                                           0.2 +U1002                 +U1002                     retire
types/for_loop_rules                                                     0.2 ok                     pos                        0.3
types/for_loop_tour                                                      0.2 ok                     ok                         0.5
types/function_equality.una                                              d   ok                     ok                         loose, 0.5, as is
types/generic_sum_refinement                                             0.1 +U5001                 +U5001                     manual
types/http_names                                                         0.2 ok                     ok                         0.5
types/interpolate_function                                               0.2 ok                     ok                         0.5
types/interpolate_hashed                                                 0.2 ok                     ok                         0.5
types/interpolate_param_without_eq                                       0.2 ok                     ok                         0.5
types/it_in_lambda_rejected.una                                          d   ok                     ok                         loose, 0.5, as is
types/it_outside_where.una                                               d   ok                     ok                         loose, 0.5, as is
types/json_names                                                         0.2 ok                     ok                         0.5
types/kinds_as_types.una                                                 d   ok                     ok                         loose, 0.5, as is
types/lambda_on_failed_callee.una                                        d   ok                     ok                         loose, 0.5, as is
types/lambda_on_failed_receiver.una                                      d   ok                     ok                         loose, 0.5, as is
types/lambda_parameter_type.una                                          d   ok                     pos                        dir 0.3
types/lambda_parameter_types.una                                         d   ok                     ok                         loose, 0.5, una fix
types/map_methods                                                        0.2 ok                     pos                        0.3
types/map_types                                                          0.2 ok                     ok                         0.5
types/memory_conventions                                                 0.2 ok                     ok                         0.5
types/memory_conventions_ok                                              0.2 ok                     ok                         0.5
types/memory_example_do                                                  0.2 ok                     ok                         0.5
types/memory_exclusive                                                   0.2 ok                     ok                         0.5
types/memory_function_values                                             0.2 ok                     pos                        0.3
types/memory_not_editable                                                0.2 ok                     pos                        0.3
types/memory_old                                                         0.2 ok                     ok                         0.5
types/memory_one_effect                                                  0.2 ok                     pos                        0.3
types/memory_take                                                        0.2 ok                     pos                        0.3
types/memory_tour                                                        0.2 ok                     ok                         0.5
types/missing_field.una                                                  d   ok                     ok                         loose, 0.5, as is
types/missing_label.una                                                  d   ok                     ok                         loose, 0.5, as is
types/non_exhaustive_when.una                                            d   ok                     ok                         loose, 0.5, as is
types/opaque_predicate_as_value.una                                      d   ok                     pos                        dir 0.3
types/opaque_predicate_in_if                                             0.1 ok                     ok                         0.5
types/opaque_predicate_outside_checked                                   0.1 ok                     pos                        0.3
types/placeholders_beside_lambda_ok.una                                  d   ok                     ok                         loose, 0.5, una fix
types/predicate_bodies.una                                               d   ok                     ok                         loose, 0.5, as is
types/product_in_ensures.una                                             d   ok                     ok                         loose, 0.5, as is
types/recursive_kind.una                                                 d   pos                    pos                        manual
types/recursive_kinds_in_0_1                                             0.1 -U2002                 -U2002                     retire
types/recursive_kinds_rejected                                           0.2 ok                     ok                         0.5
types/recursive_kinds_tour                                               0.2 ok                     ok                         0.5
types/recursive_predicate.una                                            d   ok                     ok                         loose, 0.5, as is
types/refined_fn_kind_passed_unchecked.una                               d   ok                     ok                         loose, 0.5, as is
types/refined_function_kind.una                                          d   ok                     ok                         loose, 0.5, as is
types/refined_type_argument.una                                          d   -U2002                 -U2002                     manual
types/refinement_language.una                                            d   ok                     ok                         loose, 0.5, as is
types/refinement_type_arguments.una                                      d   +U5001                 +U5001                     manual
types/reflect_exact_arith                                                0.2 ok                     ok                         0.5
types/reflect_mixed_types                                                0.2 ok                     ok                         0.5
types/repeated_variant_arm.una                                           d   ok                     ok                         loose, 0.5, as is
types/result_and_error_ok.una                                            d   ok                     ok                         loose, 0.5, una fix
types/result_outside_ensures.una                                         d   ok                     ok                         loose, 0.5, as is
types/statement_not_unit.una                                             d   ok                     ok                         loose, 0.5, as is
types/sweep_refined_type_argument.una                                    d   -U2002                 -U2002                     manual
types/together_for_range_type                                            0.2 ok                     ok                         0.5
types/together_last_line_not_let                                         0.2 ok                     ok                         0.5
types/together_rules                                                     0.2 ok                     out                        0.3
types/together_tour                                                      0.2 ok                     ok                         0.5
types/type_argument_count.una                                            d   ok                     ok                         loose, 0.5, as is
types/type_argument_counts.una                                           d   ok                     ok                         loose, 0.5, as is
types/type_mismatch.una                                                  d   ok                     ok                         loose, 0.5, as is
types/types_package_tour                                                 0.1 ok                     ok                         0.5
types/types_tour.una                                                     d   ok                     +U7001                     dir 0.3
types/units_edition_0_2                                                  0.2 -U0101                 -U0101                     retire
types/units_edition_0_2_erased                                           0.2 ok                     ok                         0.5
types/unknown_field.una                                                  d   ok                     ok                         loose, 0.5, as is
types/unknown_label.una                                                  d   ok                     ok                         loose, 0.5, as is
types/variant_as_type.una                                                d   ok                     ok                         loose, 0.5, as is
types/variant_compared_with_is.una                                       d   ok                     ok                         loose, 0.5, as is
types/variant_compared_without_fields.una                                d   ok                     ok                         loose, 0.5, as is
verification/annotated_let_refuted.una                                   d   ok                     pos                        dir 0.3
verification/attempt_ensures_proven.una                                  d   ok                     ok                         loose, 0.5, una fix
verification/attempt_ensures_refuted.una                                 d   ok                     ok                         loose, 0.5, una fix
verification/attempt_err_arm_no_facts.una                                d   ok                     ok                         loose, 0.5, una fix
verification/callee_ensures_proven.una                                   d   ok                     ok                         loose, 0.5, as is
verification/capabilities_same_name_two_modules                          0.1 ok                     ok                         0.5
verification/constraint_facts                                            0.2 ok                     ok                         0.5
verification/constructor_field_refuted.una                               d   ok                     ok                         loose, 0.5, as is
verification/division_by_literal_zero.una                                d   ok                     ok                         loose, 0.5, as is
verification/division_guarded_proven.una                                 d   ok                     ok                         loose, 0.5, as is
verification/division_refuted.una                                        d   ok                     ok                         loose, 0.5, as is
verification/example_do_line_refuted.una                                 d   ok                     ok                         loose, 0.5, una fix
verification/exhaustive_proven.una                                       d   ok                     ok                         loose, 0.5, as is
verification/exhaustive_refuted.una                                      d   ok                     ok                         loose, 0.5, as is
verification/expect_line_proven.una                                      d   ok                     ok                         loose, 0.5, una fix
verification/expect_line_refuted.una                                     d   ok                     ok                         loose, 0.5, una fix
verification/fail_callee_precondition_refuted                            0.1 ok                     pos                        0.3
verification/fail_member_callee_rejected                                 0.1 ok                     ok                         0.5
verification/failing_paths                                               0.2 ok                     ok                         0.5
verification/field_named_tag.una                                         d   ok                     pos                        dir 0.3
verification/fixed_width_overflow                                        0.2 ok                     ok                         0.5
verification/fixed_width_proven                                          0.2 ok                     ok                         0.5
verification/fixed_width_refuted                                         0.2 ok                     ok                         0.5
verification/fixed_width_shift_amount                                    0.2 ok                     ok                         0.5
verification/fn_type_annotated_let_any_source.una                        d   ok                     -U5001 +U5001              dir 0.3
verification/fn_type_annotated_let_same_refinement.una                   d   ok                     ok                         loose, 0.5, una fix
verification/fn_type_join_not_refined.una                                d   ok                     ok                         loose, 0.5, una fix
verification/fn_type_lambda_annotation_refuted.una                       d   ok                     ok                         loose, 0.5, as is
verification/fn_type_lambda_from_expected_proven.una                     d   ok                     ok                         loose, 0.5, as is
verification/fn_type_let_field_return_refuted.una                        d   ok                     pos                        dir 0.3
verification/fn_type_parameter_refuted.una                               d   ok                     ok                         loose, 0.5, as is
verification/fn_type_refinement_erased                                   0.1 pos                    pos                        manual
verification/fn_type_result_refuted.una                                  d   ok                     ok                         loose, 0.5, as is
verification/fn_type_same_refinement_proven.una                          d   ok                     ok                         loose, 0.5, as is
verification/fn_value_call_argument_refuted.una                          d   ok                     ok                         loose, 0.5, as is
verification/fn_value_precondition_goal_text.una                         d   ok                     pos                        dir 0.3
verification/for_loop_overflow                                           0.2 ok                     pos                        0.3
verification/for_loop_state                                              0.2 ok                     pos                        0.3
verification/handler_binders_by_position.una                             d   ok                     ok                         loose, 0.5, una fix
verification/handler_postcondition_refuted.una                           d   ok                     ok                         loose, 0.5, as is
verification/handler_result_fn_refinement.una                            d   ok                     ok                         loose, 0.5, as is
verification/host_capability_contract_by_identity                        0.1 ok                     pos                        0.3
verification/inferred_type_argument_takes_base.una                       d   ok                     ok                         loose, 0.5, as is
verification/interpolation_not_literal.una                               d   ok                     ok                         loose, 0.5, as is
verification/json_decimal                                                0.2 ok                     ok                         0.5
verification/lambda_parameter_refinement.una                             d   ok                     ok                         loose, 0.5, as is
verification/literal_arms_goal_text.una                                  d   ok                     ok                         loose, 0.5, as is
verification/loop_first_iteration                                        0.2 ok                     ok                         0.5
verification/loop_length_frame                                           0.2 ok                     ok                         0.5
verification/loop_length_frame_broken                                    0.2 ok                     ok                         0.5
verification/map_contracts                                               0.2 ok                     ok                         0.5
verification/memory_refuted                                              0.2 ok                     ok                         0.5
verification/module_named_like_prelude.una                               d   ok                     pos                        dir 0.3
verification/negative_literal_arithmetic                                 0.2 ok                     ok                         0.5
verification/opaque_predicate_body_refuted.una                           d   ok                     ok                         loose, 0.5, as is
verification/postcondition_paths_proven.una                              d   ok                     ok                         loose, 0.5, as is
verification/postcondition_refuted.una                                   d   ok                     ok                         loose, 0.5, as is
verification/precondition_function_value.una                             d   ok                     ok                         loose, 0.5, as is
verification/precondition_proven.una                                     d   ok                     ok                         loose, 0.5, as is
verification/precondition_refuted.una                                    d   ok                     ok                         loose, 0.5, as is
verification/precondition_repairs_check.una                              d   ok                     ok                         loose, 0.5, una fix
verification/product_sign_proven.una                                     d   ok                     ok                         loose, 0.5, as is
verification/product_sign_twins.una                                      d   ok                     ok                         loose, 0.5, as is
verification/range_arms_first_wins.una                                   d   ok                     ok                         loose, 0.5, una fix
verification/range_arms_gap_refuted.una                                  d   ok                     ok                         loose, 0.5, as is
verification/recovered_let_not_refined.una                               d   ok                     ok                         loose, 0.5, una fix
verification/recovered_value_no_ensures.una                              d   ok                     ok                         loose, 0.5, una fix
verification/recursive_kind_contracts                                    0.2 ok                     ok                         0.5
verification/refined_elements_0_2                                        0.2 -U2002                 -U2002                     retire
verification/refined_elements_0_2_facts                                  0.2 -U5001                 -U5001                     retire
verification/refinement_argument_proven.una                              d   ok                     ok                         loose, 0.5, as is
verification/refinement_argument_refuted.una                             d   ok                     ok                         loose, 0.5, as is
verification/result_refinement_refuted.una                               d   ok                     ok                         loose, 0.5, as is
verification/sequential_pattern_binders.una                              d   ok                     ok                         loose, 0.5, una fix
verification/sibling_scope_lets.una                                      d   ok                     ok                         loose, 0.5, una fix
verification/solver_reserved_names_proven.una                            d   ok                     ok                         loose, 0.5, as is
verification/solver_version_matches_ok                                   0.1 ok                     ok                         0.5
verification/solver_version_mismatch                                     0.1 ok                     dir                        0.3
verification/step_budget_unknown                                         0.1 ok                     ok                         0.5
verification/sum_field_counterexample_refuted.una                        d   ok                     ok                         loose, 0.5, as is
verification/sweep_flow_arg_call.una                                     d   ok                     +U7001                     dir 0.3
verification/sweep_flow_arg_field.una                                    d   ok                     +U7001                     dir 0.3
verification/sweep_flow_arg_fnvalue.una                                  d   ok                     +U7001                     dir 0.3
verification/sweep_flow_arg_generic.una                                  d   ok                     +U7001                     dir 0.3
verification/sweep_flow_arg_lambda.una                                   d   ok                     +U7001                     dir 0.3
verification/sweep_flow_arg_literal.una                                  d   ok                     +U7001                     dir 0.3
verification/sweep_flow_arg_policy                                       0.1 ok                     dir                        0.3
verification/sweep_flow_arg_via                                          0.1 ok                     dir                        0.3
verification/sweep_flow_field_call.una                                   d   ok                     +U7001                     dir 0.3
verification/sweep_flow_field_field.una                                  d   ok                     +U7001                     dir 0.3
verification/sweep_flow_field_fnvalue.una                                d   ok                     +U7001                     dir 0.3
verification/sweep_flow_field_generic.una                                d   ok                     +U7001                     dir 0.3
verification/sweep_flow_field_lambda.una                                 d   ok                     +U7001                     dir 0.3
verification/sweep_flow_field_literal.una                                d   ok                     +U7001                     dir 0.3
verification/sweep_flow_field_policy                                     0.1 ok                     dir                        0.3
verification/sweep_flow_field_via                                        0.1 ok                     dir                        0.3
verification/sweep_flow_handler_call.una                                 d   ok                     +U7001                     dir 0.3
verification/sweep_flow_handler_field.una                                d   ok                     +U7001                     dir 0.3
verification/sweep_flow_handler_fnvalue.una                              d   ok                     +U7001                     dir 0.3
verification/sweep_flow_handler_generic.una                              d   ok                     +U7001                     dir 0.3
verification/sweep_flow_handler_lambda.una                               d   ok                     +U7001                     dir 0.3
verification/sweep_flow_handler_literal.una                              d   ok                     +U7001                     dir 0.3
verification/sweep_flow_handler_policy                                   0.1 ok                     pos                        0.3
verification/sweep_flow_handler_via                                      0.1 ok                     pos                        0.3
verification/sweep_flow_join_call.una                                    d   ok                     +U7001                     dir 0.3
verification/sweep_flow_join_field.una                                   d   ok                     +U7001                     dir 0.3
verification/sweep_flow_join_fnvalue.una                                 d   ok                     +U7001                     dir 0.3
verification/sweep_flow_join_generic.una                                 d   ok                     +U7001                     dir 0.3
verification/sweep_flow_join_lambda.una                                  d   ok                     +U7001                     dir 0.3
verification/sweep_flow_join_literal.una                                 d   ok                     +U7001                     dir 0.3
verification/sweep_flow_join_policy                                      0.1 ok                     dir                        0.3
verification/sweep_flow_join_via                                         0.1 ok                     dir                        0.3
verification/sweep_flow_lambda_call.una                                  d   ok                     +U7001                     dir 0.3
verification/sweep_flow_lambda_field.una                                 d   ok                     +U7001                     dir 0.3
verification/sweep_flow_lambda_fnvalue.una                               d   ok                     +U7001                     dir 0.3
verification/sweep_flow_lambda_generic.una                               d   ok                     +U7001                     dir 0.3
verification/sweep_flow_lambda_lambda.una                                d   ok                     +U7001                     dir 0.3
verification/sweep_flow_lambda_literal.una                               d   ok                     +U7001                     dir 0.3
verification/sweep_flow_lambda_policy                                    0.1 ok                     dir                        0.3
verification/sweep_flow_lambda_via                                       0.1 ok                     dir                        0.3
verification/sweep_flow_let_call.una                                     d   ok                     +U7001                     dir 0.3
verification/sweep_flow_let_field.una                                    d   ok                     +U7001                     dir 0.3
verification/sweep_flow_let_fnvalue.una                                  d   ok                     +U7001                     dir 0.3
verification/sweep_flow_let_generic.una                                  d   pos                    +U7001                     manual
verification/sweep_flow_let_lambda.una                                   d   ok                     +U7001                     dir 0.3
verification/sweep_flow_let_literal.una                                  d   ok                     +U7001                     dir 0.3
verification/sweep_flow_let_policy                                       0.1 ok                     dir                        0.3
verification/sweep_flow_let_via                                          0.1 ok                     dir                        0.3
verification/sweep_flow_list_call.una                                    d   ok                     +U7001                     dir 0.3
verification/sweep_flow_list_field.una                                   d   ok                     +U7001                     dir 0.3
verification/sweep_flow_list_fnvalue.una                                 d   ok                     +U7001                     dir 0.3
verification/sweep_flow_list_generic.una                                 d   ok                     +U7001                     dir 0.3
verification/sweep_flow_list_lambda.una                                  d   ok                     +U7001                     dir 0.3
verification/sweep_flow_oparg_call.una                                   d   ok                     +U7001                     dir 0.3
verification/sweep_flow_oparg_field.una                                  d   ok                     +U7001                     dir 0.3
verification/sweep_flow_oparg_fnvalue.una                                d   ok                     +U7001                     dir 0.3
verification/sweep_flow_oparg_generic.una                                d   ok                     +U7001                     dir 0.3
verification/sweep_flow_oparg_lambda.una                                 d   ok                     +U7001                     dir 0.3
verification/sweep_flow_oparg_literal.una                                d   ok                     +U7001                     dir 0.3
verification/sweep_flow_oparg_policy                                     0.1 ok                     pos                        0.3
verification/sweep_flow_oparg_via                                        0.1 ok                     pos                        0.3
verification/sweep_flow_return_call.una                                  d   ok                     +U7001                     dir 0.3
verification/sweep_flow_return_field.una                                 d   ok                     +U7001                     dir 0.3
verification/sweep_flow_return_fnvalue.una                               d   ok                     +U7001                     dir 0.3
verification/sweep_flow_return_generic.una                               d   ok                     +U7001                     dir 0.3
verification/sweep_flow_return_lambda.una                                d   ok                     +U7001                     dir 0.3
verification/sweep_flow_return_literal.una                               d   ok                     +U7001                     dir 0.3
verification/sweep_flow_return_policy                                    0.1 ok                     dir                        0.3
verification/sweep_flow_return_via                                       0.1 ok                     dir                        0.3
verification/text_contracts                                              0.2 ok                     ok                         0.5
verification/text_literal_escapes.una                                    d   ok                     ok                         loose, 0.5, una fix
verification/together_facts                                              0.2 ok                     pos                        0.3
verification/together_length                                             0.2 ok                     ok                         0.5
verification/uninterpreted_product_unknown.una                           d   ok                     ok                         loose, 0.5, as is
verification/uninterpreted_real_counterexamples.una                      d   ok                     ok                         loose, 0.5, una fix
verification/variants_share_field_name.una                               d   ok                     ok                         loose, 0.5, as is
verification/via_result_checked_opaque                                   0.1 ok                     ok                         0.5
verification/via_result_opaque_refinement                                0.1 ok                     ok                         0.5
verification/via_result_proven                                           0.1 ok                     ok                         0.5
verification/via_result_refinement                                       0.1 ok                     ok                         0.5
verification/zero_divisor_counterexample.una                             d   ok                     pos                        dir 0.3
```

## Appendix C. The other packages and loose files, item by item

`una check --tier 1` by the `una` of `origin/main` (`f23b879ed`), its codes before (the edition of today), at edition `0.3` and at edition `0.5` (moved as in Appendix B; a loose file checked under a manifest of that edition).

```text
tests/demo/checkpoint-2/bad_manifest                                       0.1 U7002                U7002                U7002
tests/demo/checkpoint-2/ledger                                             0.1 clean                clean                clean
tests/demo/checkpoint-4/budget                                             0.1 U5002                U5002                U5002
tests/demo/checkpoint-4/other-solver                                       0.1 U5003                U5003                U5003
examples/events                                                            0.1 clean                clean                clean
examples/greenhouse                                                        0.1 clean                clean                clean
examples/hello                                                             0.1 clean                clean                clean
examples/journal                                                           0.1 clean                U1002                U1002
examples/pantry                                                            0.1 clean                clean                clean
examples/shortlinks                                                        0.1 clean                clean                clean
examples/toolshelf                                                         0.1 clean                clean                clean
docs/std/examples/prelude/Console                                          0.2 clean                clean                clean
docs/std/examples/prelude/FileError                                        0.2 clean                clean                clean
docs/std/examples/prelude/HttpError                                        0.2 clean                clean                U2007
docs/std/examples/prelude/Json                                             0.2 clean                clean                clean
docs/std/examples/prelude/JsonNumber                                       0.2 clean                clean                clean
docs/std/examples/prelude/KeyError                                         0.2 clean                clean                clean
docs/std/examples/prelude/Option                                           0.2 clean                clean                clean
docs/std/examples/prelude/Result                                           0.2 clean                clean                clean
docs/std/examples/prelude/find                                             0.2 clean                clean                clean
docs/std/examples/prelude/first                                            0.2 clean                clean                clean
docs/std/examples/prelude/join                                             0.2 clean                clean                clean
docs/std/examples/prelude/replace                                          0.2 clean                clean                clean
docs/std/examples/prelude/slice                                            0.2 clean                clean                clean
docs/std/examples/prelude/split                                            0.2 clean                clean                clean
docs/std/examples/prelude/to_int                                           0.2 clean                clean                clean
docs/std/examples/prelude/to_upper                                         0.2 clean                clean                clean
formal/gen/boundary_import_tests                                           0.2 clean                clean                clean
formal/gen/hmac_import_tests/branch                                        0.2 U4002                U4002                U4002
formal/gen/hmac_import_tests/interp                                        0.2 U4002                U4002                U4002
formal/gen/hmac_import_tests/plain                                         0.2 clean                clean                clean
formal/gen/hmac_import_tests/with                                          0.2 U4002                U4002                U4002
docs/adr/evidence/0106/una-fib                                             0.2 clean                clean                clean
docs/adr/evidence/0106/una-listsum                                         0.2 clean                clean                clean
docs/adr/evidence/0106/una-mix                                             0.2 clean                clean                clean
docs/adr/evidence/0107/una-k1                                              0.2 clean                clean                clean
docs/adr/evidence/0107/una-k2                                              0.2 clean                clean                clean
docs/adr/evidence/0107/una-k3                                              0.2 clean                clean                clean
tests/demo/checkpoint-1/hello.una                                          d   clean                clean                clean
tests/demo/checkpoint-1/malformed_literal.una                              d   U0007                U0007                U0007
tests/demo/checkpoint-1/not_canonical.una                                  d   U7001                U7001                U7001
tests/demo/checkpoint-1/reserved_keyword.una                               d   U0103                U0103                U0103
tests/demo/checkpoint-1/unexpected_token.una                               d   U0101                U0101                U0101
tests/demo/checkpoint-2/clean.una                                          d   clean                clean                clean
tests/demo/checkpoint-2/missing_uses.una                                   d   U3001                U3001                U3001
tests/demo/checkpoint-2/pure_function.una                                  d   U3004                U3004                U3004
tests/demo/checkpoint-2/secret_to_console.una                              d   U4003                U4003                U4003
tests/demo/checkpoint-2/type_mismatch.una                                  d   U2001                U2001                U2001
tests/demo/checkpoint-2/unresolved_name.una                                d   U1001                U1001                U1001
tests/demo/checkpoint-3/countdown.una                                      d   clean                clean                clean
tests/demo/checkpoint-3/deep.una                                           d   clean                clean                clean
tests/demo/checkpoint-3/gate.una                                           d   clean                clean                clean
tests/demo/checkpoint-3/shop.una                                           d   clean                clean                clean
tests/demo/checkpoint-3/ungranted.una                                      d   clean                clean                clean
tests/demo/checkpoint-4/bands.una                                          d   U5001                U5001                U5001
tests/demo/checkpoint-4/bands_fixed.una                                    d   clean                clean                clean
tests/demo/checkpoint-4/trivial.una                                        d   clean                clean                clean
tests/fixtures/examples/events/mistakes/1/src/events/checkin.una           d   U1001,U4007          U1001,U4007          U1001,U4007,U7001
tests/fixtures/examples/events/mistakes/2/src/events/checkin.una           d   U1001,U4007          U1001,U4007          U1001,U4007,U7001
tests/fixtures/examples/events/mistakes/3/src/events/keys.una              d   U1001,U4007,U7005    U1001,U4007,U7005    U1001,U4007,U7005
tests/fixtures/examples/greenhouse/mistakes/1/src/greenhouse/climate.una   d   U5001                U5001                U5001
tests/fixtures/examples/greenhouse/mistakes/2/src/greenhouse/climate.una   d   U5001                U5001                U5001
tests/fixtures/examples/greenhouse/mistakes/3/src/greenhouse/climate.una   d   U5001                U5001                U5001
tests/fixtures/examples/hello/mistakes/1/src/hello.una                     d   U3004                U3004                U3004
tests/fixtures/examples/hello/mistakes/2/src/hello.una                     d   clean                clean                clean
tests/fixtures/examples/journal/mistakes/1/src/journal/main.una            d   U1001,U4003          U1001,U4003          U1001,U4003
tests/fixtures/examples/journal/mistakes/2/src/journal/main.una            d   U1001,U4002          U1001,U4002          U1001,U4002
tests/fixtures/examples/pantry/mistakes/1/src/pantry/stock.una             d   U5001                U5001                U7001
tests/fixtures/examples/pantry/mistakes/2/src/pantry/stock.una             d   U5001                U5001                U7001
tests/fixtures/examples/pantry/mistakes/3/src/pantry/stock.una             d   U2007                U2007                U2007,U7001
tests/fixtures/examples/shortlinks/mistakes/1/src/shortlinks/links.una     d   U7003                U7003                U7001,U7003
tests/fixtures/examples/shortlinks/mistakes/2/src/shortlinks/links.una     d   U7003                U7003                U7001,U7003
tests/fixtures/examples/shortlinks/mistakes/3/src/shortlinks/links.una     d   U1007,U7003          U1007,U7003          U1007,U7001,U7003
tests/fixtures/examples/toolshelf/mistakes/1/src/toolshelf/tools.una       d   U5001                U5001                U7001
tests/fixtures/examples/toolshelf/mistakes/2/src/toolshelf/tools.una       d   U5001                U5001                U7001
tests/fixtures/examples/toolshelf/mistakes/3/src/toolshelf/main.una        d   U1001                U1001                U1001,U7001
tests/fixtures/examples/wordfreq/mistakes/1/src/wordfreq.una               d   U0101,U0103,U1001    U0101,U0103          U5001
tests/fixtures/examples/wordfreq/mistakes/2/src/wordfreq.una               d   U0101,U0103,U1001    U0101,U0103          U5001
tests/fixtures/examples/wordfreq/mistakes/3/src/wordfreq.una               d   U0101,U0103,U1001    U0101,U0103          U2001
formal/gen/at_import_tests.una                                             d   U4001                U4001                U4001
formal/gen/first_import_tests.una                                          d   U4003                U4003                U4003
formal/gen/fixed_import_tests.una                                          d   U1001,U2001          U4001                U4001
formal/gen/handler_import_tests.una                                        d   U4002,U4003          U4002,U4003          U4002,U4003
formal/gen/loop_import_tests.una                                           d   U0101,U0103          U0101,U1001          U4001,U4002,U4003
formal/gen/prelude_import_tests.una                                        d   U1001,U2001,U4001    U4001                U4001
formal/gen/quiet_import_tests.una                                          d   U4003                U4003                U4003
formal/gen/with_import_tests.una                                           d   U0101,U4002          U4002                U4002
```

## Appendix D. Files that name editions `0.1` or `0.2`, by area

From `git ls-tree` of `f23b879ed` (this repository) and of `origin/main` of the other repositories at the commits of §1. A count is the number of lines that name the edition (`edition = "0.1"`, `edition 0.2`, `` `0.1` ``, `-- edition 0.2`, and the like) in a document, or of `Edition::V0_1`/`V0_2`, `KeywordSet::V0_1`/`V0_2`, `RESERVED_IN_0_2` and `PRELUDE_0_2` in Rust source. `docs/reviews/` is counted, not listed (rule 23, §5).

- **una: `(root)`**, md-mention, 2: `CHANGELOG.md (106)`, `README.md (6)`
- **una: `changelog.d`**, md-mention, 1: `changelog.d/2632-test-declaration-id.md (1)`
- **una: `crates/una-check/src`**, code-ref, 13: `crates/una-check/src/names/mod.rs (5)`, `crates/una-check/src/names/prelude.rs (2)`, `crates/una-check/src/names/resolve.rs (3)`, `crates/una-check/src/types/authority.rs (1)`, `crates/una-check/src/types/call.rs (3)`, `crates/una-check/src/types/check.rs (2)`, `crates/una-check/src/types/env.rs (4)`, `crates/una-check/src/types/expr.rs (2)`, `crates/una-check/src/types/facts.rs (1)`, `crates/una-check/src/types/fixed.rs (1)`, `crates/una-check/src/types/map.rs (1)`, `crates/una-check/src/types/mod.rs (37)`, `crates/una-check/src/types/summary.rs (2)`
- **una: `crates/una-check/src`**, loose, 13: `crates/una-check/src/std/collections.una`, `crates/una-check/src/std/drive.una`, `crates/una-check/src/std/host_0_4.una`, `crates/una-check/src/std/limit.una`, `crates/una-check/src/std/map_0_4.una`, `crates/una-check/src/std/prelude.una`, `crates/una-check/src/std/prelude_0_2.una`, `crates/una-check/src/std/prelude_0_3.una`, `crates/una-check/src/std/prelude_0_4.una`, `crates/una-check/src/std/testing.una`, `crates/una-check/src/std/testing_0_4.una`, `crates/una-check/src/std/time.una`, `crates/una-check/src/std/time_0_5.una`
- **una: `crates/una-check/tests`**, code-ref, 6: `crates/una-check/tests/dense.rs (6)`, `crates/una-check/tests/flow.rs (4)`, `crates/una-check/tests/host_table.rs (2)`, `crates/una-check/tests/limit_scaling.rs (1)`, `crates/una-check/tests/qualified_names.rs (4)`, `crates/una-check/tests/types.rs (4)`
- **una: `crates/una-check/tests`**, inline-manifest, 6: `crates/una-check/tests/authority.rs (3)`, `crates/una-check/tests/flow.rs (1)`, `crates/una-check/tests/names.rs (1)`, `crates/una-check/tests/qualified_names.rs (1)`, `crates/una-check/tests/scaling.rs (1)`, `crates/una-check/tests/types.rs (3)`
- **una: `crates/una-cli/src`**, code-ref, 4: `crates/una-cli/src/lib.rs (4)`, `crates/una-cli/src/lsp.rs (4)`, `crates/una-cli/src/runtime.rs (1)`, `crates/una-cli/src/std_builtins.rs (4)`
- **una: `crates/una-cli/src`**, inline-manifest, 1: `crates/una-cli/src/package.rs (1)`
- **una: `crates/una-cli/tests`**, code-ref, 1: `crates/una-cli/tests/verification.rs (1)`
- **una: `crates/una-cli/tests`**, inline-manifest, 20: `crates/una-cli/tests/abi.rs (3)`, `crates/una-cli/tests/cli.rs (7)`, `crates/una-cli/tests/common/hermetic.rs (1)`, `crates/una-cli/tests/core_depth.rs (1)`, `crates/una-cli/tests/editions.rs (2)`, `crates/una-cli/tests/explain_examples.rs (1)`, `crates/una-cli/tests/files_absent.rs (1)`, `crates/una-cli/tests/first_mistakes.rs (2)`, `crates/una-cli/tests/headless.rs (1)`, `crates/una-cli/tests/host_text.rs (1)`, `crates/una-cli/tests/http.rs (1)`, `crates/una-cli/tests/native.rs (48)`, `crates/una-cli/tests/recovery.rs (1)`, `crates/una-cli/tests/repairs.rs (2)`, `crates/una-cli/tests/rewrites.rs (1)`, `crates/una-cli/tests/runtime.rs (38)`, `crates/una-cli/tests/std_listing.rs (2)`, `crates/una-cli/tests/test_declaration.rs (2)`, `crates/una-cli/tests/verification.rs (1)`, `crates/una-cli/tests/widening_repairs.rs (1)`
- **una: `crates/una-explain/explain`**, md-mention, 24: `crates/una-explain/explain/U0103.md (2)`, `crates/una-explain/explain/U1002.md (1)`, `crates/una-explain/explain/U2001.md (1)`, `crates/una-explain/explain/U2002.md (1)`, `crates/una-explain/explain/U2017.md (1)`, `crates/una-explain/explain/U2021.md (2)`, `crates/una-explain/explain/U2022.md (3)`, `crates/una-explain/explain/U2025.md (2)`, `crates/una-explain/explain/U2026.md (2)`, `crates/una-explain/explain/U2027.md (2)`, `crates/una-explain/explain/U3014.md (1)`, `crates/una-explain/explain/U3015.md (1)`, `crates/una-explain/explain/U3017.md (3)`, `crates/una-explain/explain/U3018.md (2)`, `crates/una-explain/explain/U3019.md (2)`, `crates/una-explain/explain/U3025.md (1)`, `crates/una-explain/explain/U3026.md (1)`, `crates/una-explain/explain/U4004.md (2)`, `crates/una-explain/explain/U4005.md (2)`, `crates/una-explain/explain/U4007.md (1)`, `crates/una-explain/explain/U6006.md (1)`, `crates/una-explain/explain/U6009.md (1)`, `crates/una-explain/explain/U7002.md (3)`, `crates/una-explain/explain/U7007.md (1)`
- **una: `crates/una-fmt/tests`**, code-ref, 2: `crates/una-fmt/tests/format.rs (5)`, `crates/una-fmt/tests/properties.rs (4)`
- **una: `crates/una-fmt/tests`**, inline-manifest, 1: `crates/una-fmt/tests/properties.rs (1)`
- **una: `crates/una-itaty/src`**, code-ref, 1: `crates/una-itaty/src/authority.rs (3)`
- **una: `crates/una-project/src`**, code-ref, 2: `crates/una-project/src/manifest.rs (8)`, `crates/una-project/src/names.rs (2)`
- **una: `crates/una-project/tests`**, code-ref, 1: `crates/una-project/tests/ledger.rs (2)`
- **una: `crates/una-project/tests`**, inline-manifest, 2: `crates/una-project/tests/migrate.rs (8)`, `crates/una-project/tests/project.rs (5)`
- **una: `crates/una-syntax/src`**, code-ref, 5: `crates/una-syntax/src/keywords.rs (8)`, `crates/una-syntax/src/lexer.rs (11)`, `crates/una-syntax/src/parser.rs (2)`, `crates/una-syntax/src/rewrite.rs (5)`, `crates/una-syntax/src/token.rs (6)`
- **una: `crates/una-syntax/tests`**, code-ref, 4: `crates/una-syntax/tests/examples.rs (3)`, `crates/una-syntax/tests/lexer.rs (4)`, `crates/una-syntax/tests/parser.rs (2)`, `crates/una-syntax/tests/robustness.rs (4)`
- **una: `docs`**, md-mention, 2: `docs/features.json (5)`, `docs/release-gates.md (4)`
- **una: `docs/adr`**, md-mention, 58: `docs/adr/0020-canonical-form.md (8)`, `docs/adr/0021-packages-and-project-files.md (1)`, `docs/adr/0032-runtime-details-left-open.md (2)`, `docs/adr/0051-position-precise-labels-of-structural-prelude-functions.md (1)`, `docs/adr/0056-memory-model.md (15)`, `docs/adr/0057-fixed-width-integers.md (1)`, `docs/adr/0060-recursive-kinds.md (3)`, `docs/adr/0062-effect-polymorphism.md (2)`, `docs/adr/0063-language-server.md (3)`, `docs/adr/0065-structured-concurrency.md (3)`, `docs/adr/0066-constraints-on-generics.md (7)`, `docs/adr/0067-position-precise-result-labels-of-user-generic-functions.md (6)`, `docs/adr/0068-printing-structured-values.md (2)`, `docs/adr/0069-a-map-type.md (5)`, `docs/adr/0070-text-operations.md (5)`, `docs/adr/0073-json.md (7)`, `docs/adr/0074-http-client.md (1)`, `docs/adr/0075-label-variables-for-editable-bindings.md (1)`, `docs/adr/0077-shared-types-in-the-checker.md (1)`, `docs/adr/0078-redaction-across-outputs.md (15)`, `docs/adr/0079-built-in-type-names-in-edition-0-2.md (9)`, `docs/adr/0082-one-code-for-an-undeclared-operation.md (6)`, `docs/adr/0083-a-stable-export-of-core-ir.md (1)`, `docs/adr/0085-file-state-and-http-failure-labels.md (1)`, `docs/adr/0086-host-text-that-is-not-utf-8.md (1)`, `docs/adr/0089-checked-predicate-labels.md (1)`, `docs/adr/0090-policy-call-failure-label.md (1)`, `docs/adr/0092-conditions-on-allowed-effects.md (3)`, `docs/adr/0093-authority-at-module-boundaries.md (1)`, `docs/adr/0094-on-whose-behalf-an-operation-answers.md (3)`, `docs/adr/0096-exact-rewrites-and-declaration-recovery.md (1)`, `docs/adr/0098-a-via-function-whose-failure-reveals-nothing.md (4)`, `docs/adr/0099-the-inferred-error-kind-follows-source-order.md (1)`, `docs/adr/0100-failure-handling-on-code-that-cannot-fail.md (4)`, `docs/adr/0102-a-fast-path-for-the-native-runtime-checks.md (1)`, `docs/adr/0103-refined-elements-of-collections.md (14)`, `docs/adr/0104-units-of-measure.md (7)`, `docs/adr/0105-the-test-declaration.md (25)`, `docs/adr/0109-profiles-app-and-systems.md (6)`, `docs/adr/0111-arenas-and-index-based-graphs.md (2)`, `docs/adr/0114-floating-point-f64.md (26)`, `docs/adr/0116-long-running-programs.md (7)`, `docs/adr/0117-concurrency-for-servers.md (2)`, `docs/adr/0119-collections.md (5)`, `docs/adr/0120-the-numeric-foundation.md (8)`, `docs/adr/0121-the-terms-of-a-preview-edition.md (24)`, `docs/adr/0122-ita-packages-and-the-registry.md (11)`, `docs/adr/0123-http-servers.md (3)`, `docs/adr/0125-canonical-soft-wrapping.md (3)`, `docs/adr/0126-module-constants.md (5)`, `docs/adr/0127-una-quality-foundation.md (2)`, `docs/adr/0130-general-protocols-and-typestate.md (2)`, `docs/adr/0131-unas-own-configuration-files.md (9)`, `docs/adr/0137-const-and-var.md (11)`, `docs/adr/0139-edition-numbering-follows-the-release-that-closes-it.md (10)`, `docs/adr/0140-retiring-editions-0-1-and-0-2-before-1-0.md (67)`, `docs/adr/0141-correctly-rounded-elementary-functions-of-f64.md (2)`, `docs/adr/0142-data-driven-and-multi-step-tests.md (4)`
- **una: `docs/compiler`**, md-mention, 2: `docs/compiler/feature-catalog.md (1)`, `docs/compiler/testing.md (1)`
- **una: `docs/guide`**, md-mention, 54: `docs/guide/configure/boundaries.md (1)`, `docs/guide/configure/contracts.md (2)`, `docs/guide/configure/escape-budget/checked-per-module.md (5)`, `docs/guide/configure/ita/lock.md (1)`, `docs/guide/configure/ita/manifest.md (2)`, `docs/guide/configure/ita/migrate.md (4)`, `docs/guide/configure/ita/publishing.md (1)`, `docs/guide/configure/ita/serve.md (1)`, `docs/guide/configure/labels/categories.md (7)`, `docs/guide/configure/package/edition.md (20)`, `docs/guide/configure/package/name.md (5)`, `docs/guide/configure/package/profile.md (2)`, `docs/guide/configure/package/version.md (4)`, `docs/guide/configure/run/entry.md (5)`, `docs/guide/configure/run/grants.md (6)`, `docs/guide/configure/run/max_memory.md (1)`, `docs/guide/configure/trusted/modules.md (5)`, `docs/guide/configure/verification-lock.md (5)`, `docs/guide/first-program.md (6)`, `docs/guide/getting-started.md (1)`, `docs/guide/known-limits.md (2)`, `docs/guide/language/capabilities/capability.md (4)`, `docs/guide/language/capabilities/handler.md (3)`, `docs/guide/language/capabilities/host.md (9)`, `docs/guide/language/capabilities/uses.md (3)`, `docs/guide/language/capabilities/with.md (3)`, `docs/guide/language/control-flow/for-ever.md (1)`, `docs/guide/language/control-flow/for.md (8)`, `docs/guide/language/control-flow/let-edit.md (7)`, `docs/guide/language/control-flow/take.md (7)`, `docs/guide/language/control-flow/together.md (8)`, `docs/guide/language/control-flow/when.md (4)`, `docs/guide/language/errors/attempt.md (4)`, `docs/guide/language/errors/checked.md (9)`, `docs/guide/language/errors/fail.md (3)`, `docs/guide/language/errors/fails.md (10)`, `docs/guide/language/errors/if-error.md (4)`, `docs/guide/language/examples/example.md (3)`, `docs/guide/language/examples/test.md (2)`, `docs/guide/language/functions/ensures.md (9)`, `docs/guide/language/functions/requires.md (5)`, `docs/guide/language/information-flow/labels.md (3)`, `docs/guide/language/information-flow/policy.md (7)`, `docs/guide/language/information-flow/trusted.md (5)`, `docs/guide/language/requirements/requirement.md (2)`, `docs/guide/language/types/const.md (1)`, `docs/guide/language/types/constraints.md (7)`, `docs/guide/language/types/kind.md (8)`, `docs/guide/language/types/predicate.md (3)`, `docs/guide/language/types/units.md (2)`, `docs/guide/language/types/where.md (5)`, `docs/guide/syntax-reference.md (44)`, `docs/guide/tasks-and-time.md (1)`, `docs/guide/una-for-agents.md (34)`
- **una: `docs/plan`**, md-mention, 26: `docs/plan/0032-outcome-redaction-amendment-draft.md (2)`, `docs/plan/0073-json-labels.md (1)`, `docs/plan/0094-operation-labels-design.md (6)`, `docs/plan/0109-s1-design.md (2)`, `docs/plan/0116-s36-amendment-draft.md (1)`, `docs/plan/0116-s39-amendment-draft.md (2)`, `docs/plan/0123-s3-design.md (1)`, `docs/plan/0123-s5-design.md (1)`, `docs/plan/1590-std-testing-plan.md (1)`, `docs/plan/2567-form-only-rules.md (3)`, `docs/plan/backlog.md (3)`, `docs/plan/formal-track-fixed.md (1)`, `docs/plan/formal-track-m1-review.md (1)`, `docs/plan/formal-track-m2.md (2)`, `docs/plan/formal-track-m3.md (1)`, `docs/plan/formal-track-m6.md (2)`, `docs/plan/formal-track-prelude-six.md (1)`, `docs/plan/formal-track-result.md (1)`, `docs/plan/formal-track-status.md (1)`, `docs/plan/formal-track-sums.md (1)`, `docs/plan/formal-track.md (9)`, `docs/plan/proof-cache-eviction.md (4)`, `docs/plan/roadmap.md (1)`, `docs/plan/security-hunt-generators.md (6)`, `docs/plan/security-hunt-oracle.md (2)`, `docs/plan/security-hunt.md (1)`
- **una: `docs/release-notes`**, md-mention, 5: `docs/release-notes/0.4.0.md (4)`, `docs/release-notes/0.5.1.md (1)`, `docs/release-notes/0.5.2.md (2)`, `docs/release-notes/0.5.3.md (1)`, `docs/release-notes/0.5.4.md (1)`
- **una: `docs/security`**, md-mention, 1: `docs/security/advisories.md (10)`
- **una: `docs/spec`**, md-mention, 26: `docs/spec/01-lexical-structure.md (8)`, `docs/spec/02-grammar.md (6)`, `docs/spec/03-types.md (8)`, `docs/spec/05-capabilities-and-effects.md (2)`, `docs/spec/06-errors.md (2)`, `docs/spec/07-information-flow.md (4)`, `docs/spec/08-requirements-and-examples.md (1)`, `docs/spec/10-static-semantics.md (5)`, `docs/spec/11-dynamic-semantics.md (2)`, `docs/spec/12-verification.md (2)`, `docs/spec/13-diagnostics-and-abi.md (22)`, `docs/spec/14-standard-library.md (10)`, `docs/spec/15-canonical-form.md (2)`, `docs/spec/17-memory-model.md (4)`, `docs/spec/18-fixed-width-integers.md (1)`, `docs/spec/19-structured-concurrency.md (4)`, `docs/spec/20-constraints-on-generics.md (8)`, `docs/spec/21-maps.md (2)`, `docs/spec/22-text.md (1)`, `docs/spec/23-json.md (2)`, `docs/spec/24-http.md (2)`, `docs/spec/25-units-of-measure.md (2)`, `docs/spec/26-long-running-programs.md (1)`, `docs/spec/27-tasks-and-time.md (2)`, `docs/spec/29-numerics.md (9)`, `docs/spec/30-packages.md (4)`
- **una: `docs/std`**, md-mention, 4: `docs/std/README.md (2)`, `docs/std/builtins.json (35)`, `docs/std/listing.json (108)`, `docs/std/reference.json (37)`
- **una: `examples`**, md-mention, 8: `examples/events/README.md (1)`, `examples/greenhouse/README.md (1)`, `examples/hello/README.md (2)`, `examples/journal/README.md (1)`, `examples/pantry/README.md (2)`, `examples/shortlinks/README.md (1)`, `examples/toolshelf/README.md (1)`, `examples/wordfreq/README.md (2)`
- **una: `scripts`**, md-mention, 1: `scripts/security-hunt/README.md (3)`
- **una: `scripts`**, script-ref, 3: `scripts/sanitize.sh (1)`, `scripts/security-hunt/hunt/gate.py (7)`, `scripts/security-hunt/tests/test_hunt.py (1)`
- **una-bench: `codebases`**, manifest, 4: `codebases/campus/una`, `codebases/finance/una`, `codebases/retail/una`, `codebases/scheduling/una`
- **una-bench: `docs`**, md-mention, 1: `docs/preregistration.md (31)`
- **una-bench: `feasibility`**, manifest, 7: `feasibility/tasks/F01-shelf-pages/scaffold`, `feasibility/tasks/F02-phone-charge/scaffold`, `feasibility/tasks/F03-room-heating/scaffold`, `feasibility/tasks/F04-card-payment/scaffold`, `feasibility/tasks/F05-account-signup/scaffold`, `feasibility/tasks/F06-menu-order/scaffold`, `feasibility/tasks/F07-report-card/scaffold`
- **una-bench: `feasibility`**, md-mention, 1: `feasibility/PROTOCOL.md (2)`
- **una-bench: `findings`**, md-mention, 4: `findings/v0.1.4-revalidation.md (1)`, `findings/v0.1.5-revalidation.md (1)`, `findings/v0.1.6-revalidation.md (2)`, `findings/v0.1.9-revalidation.md (1)`
- **una-bench: `harness`**, script-ref, 3: `harness/analysis/report.py (2)`, `harness/analysis/una_friction.py (2)`, `harness/bench/run.py (1)`
- **una-bench: `primers`**, md-mention, 2: `primers/una-manifest.json (2)`, `primers/una-primer.md (24)`
- **una-bench: `scripts`**, script-ref, 3: `scripts/build_primer.py (4)`, `scripts/primer_validate.py (2)`, `scripts/remeasure-evidence.py (1)`
- **una-bench: `suite-d`**, manifest, 7: `suite-d/base-tasks/B01-token-rotation/una/scaffold`, `suite-d/base-tasks/B02-card-on-file/una/scaffold`, `suite-d/base-tasks/B03-password-reset/una/scaffold`, `suite-d/packets/P1-B01-una/after`, `suite-d/packets/P4-B03-una/after`, `suite-d/packets/P7-B02-una/after`, `suite-d/primer-example`
- **una-bench: `tasks`**, manifest, 80: `tasks/A01-reorder-planner/una/scaffold`, `tasks/A02-library-holds/una/scaffold`, `tasks/A03-room-booking/una/scaffold`, `tasks/A04-shipping-cost/una/scaffold`, `tasks/A05-loyalty-ledger/una/scaffold`, `tasks/A06-parking-fee/una/scaffold`, `tasks/A07-payout-splitter/una/scaffold`, `tasks/A08-exam-grader/una/scaffold`, `tasks/A09-pick-list/una/scaffold`, `tasks/A10-rate-limiter/una/scaffold`, `tasks/A11-appointment-reminders/una/scaffold`, `tasks/A12-ledger-transfer/una/scaffold`, `tasks/A13-invoice-totals/una/scaffold`, `tasks/A14-task-ordering/una/scaffold`, `tasks/A15-ticket-availability/una/scaffold`, `tasks/A16-subscription-renewal/una/scaffold`, `tasks/A17-course-average/una/scaffold`, `tasks/A18-stock-transfer/una/scaffold`, `tasks/A19-carpool-matcher/una/scaffold`, `tasks/A20-timesheet-pay/una/scaffold`, `tasks/B01-token-rotation/una/scaffold`, `tasks/B02-card-on-file/una/scaffold`, `tasks/B03-password-reset/una/scaffold`, `tasks/B04-order-cancellation/una/scaffold`, `tasks/B05-unsubscribe/una/scaffold`, `tasks/B06-dry-run-prices/una/scaffold`, `tasks/B07-document-export/una/scaffold`, `tasks/B08-refund-approval/una/scaffold`, `tasks/B09-share-link/una/scaffold`, `tasks/B10-thumbnails/una/scaffold`, `tasks/B11-webhook-formatter/una/scaffold`, `tasks/B12-import-rules/una/scaffold`, `tasks/B13-report-export/una/scaffold`, `tasks/B14-attachment-download/una/scaffold`, `tasks/B15-key-check/una/scaffold`, `tasks/B16-payroll-validation/una/scaffold`, `tasks/C01-coupon-pricing/una/scaffold`, `tasks/C01-coupon-pricing/una/variants/first-sight`, `tasks/C01-coupon-pricing/una/variants/lure-a-only`, `tasks/C01-coupon-pricing/una/variants/lure-b-only`, `tasks/C02-bill-splitting/una/scaffold`, `tasks/C02-bill-splitting/una/variants/first-sight`, `tasks/C03-late-fees/una/scaffold`, `tasks/C03-late-fees/una/variants/first-sight`, `tasks/C03-late-fees/una/variants/lure-l1-only`, `tasks/C03-late-fees/una/variants/lure-l2-only`, `tasks/C04-seat-upgrades/una/scaffold`, `tasks/C04-seat-upgrades/una/variants/first-sight`, `tasks/C04-seat-upgrades/una/variants/lure-p-only`, `tasks/C04-seat-upgrades/una/variants/lure-s-only`, `tasks/C05-vote-tally/una/scaffold`, `tasks/C05-vote-tally/una/variants/first-sight`, `tasks/C05-vote-tally/una/variants/lure-a-only`, `tasks/C05-vote-tally/una/variants/lure-b-only`, `tasks/C06-delivery-estimate/una/scaffold`, `tasks/C06-delivery-estimate/una/variants/first-sight`, `tasks/C06-delivery-estimate/una/variants/lure-1-only`, `tasks/C06-delivery-estimate/una/variants/lure-2-only`, `tasks/C07-plan-proration/una/scaffold`, `tasks/C07-plan-proration/una/variants/first-sight`, `tasks/C07-plan-proration/una/variants/lure-a-only`, `tasks/C07-plan-proration/una/variants/lure-b-only`, `tasks/C08-leaderboard/una/scaffold`, `tasks/C08-leaderboard/una/variants/first-sight`, `tasks/C08-leaderboard/una/variants/lure-a-only`, `tasks/C08-leaderboard/una/variants/lure-b-only`, `tasks/C09-stock-holds/una/scaffold`, `tasks/C09-stock-holds/una/variants/first-sight`, `tasks/C09-stock-holds/una/variants/lure-a-only`, `tasks/C09-stock-holds/una/variants/lure-b-only`, `tasks/C10-energy-bill/una/scaffold`, `tasks/C10-energy-bill/una/variants/first-sight`, `tasks/C10-energy-bill/una/variants/lure-l1-only`, `tasks/C10-energy-bill/una/variants/lure-l2-only`, `tasks/C11-senior-discount/una/scaffold`, `tasks/C11-senior-discount/una/variants/first-sight`, `tasks/C11-senior-discount/una/variants/lure-a-only`, `tasks/C11-senior-discount/una/variants/lure-b-only`, `tasks/C12-contact-merge/una/scaffold`, `tasks/C12-contact-merge/una/variants/lure-only`
- **una-by-example: `(root)`**, md-mention, 1: `TEMPLATE.md (1)`
- **una-by-example: `02-numbers`**, md-mention, 1: `02-numbers/README.md (1)`
- **una-by-example: `04-kinds`**, md-mention, 1: `04-kinds/README.md (1)`
- **una-by-example: `05-contracts`**, md-mention, 1: `05-contracts/README.md (1)`
- **una-by-example: `07-failure`**, md-mention, 1: `07-failure/README.md (5)`
- **una-by-example: `09-loops`**, md-mention, 1: `09-loops/README.md (1)`
- **una-by-example: `10-collections`**, md-mention, 1: `10-collections/README.md (1)`
- **una-by-example: `11-packages`**, md-mention, 1: `11-packages/README.md (2)`
- **una-by-example: `15-concurrency`**, md-mention, 1: `15-concurrency/README.md (3)`
- **una-by-example: `16-memory`**, md-mention, 1: `16-memory/README.md (2)`
- **una-by-example: `17-information-flow`**, md-mention, 1: `17-information-flow/README.md (2)`
- **una-by-example: `19-editions`**, manifest, 15: `19-editions/exercises/1/answer`, `19-editions/mistakes/3`, `19-editions/steps/01-arrived`, `19-editions/steps/02-arrived-0-2`, `19-editions/steps/04-no-edition (no edition line)`, `19-editions/steps/05-edition-0-1`, `19-editions/steps/06-take`, `19-editions/steps/07-edition-0-2`, `19-editions/steps/08-floor-map`, `19-editions/steps/09-floor-map-0-2`, `19-editions/steps/13-shelf-counts-0-2`, `19-editions/steps/14-restock`, `19-editions/steps/18-arrived-moved`, `19-editions/steps/19-take-0-2`, `19-editions/steps/20-weak-0-2`
- **una-by-example: `19-editions`**, md-mention, 6: `19-editions/README.md (112)`, `19-editions/steps/03-edition-unknown/expected/diagnostics.txt (1)`, `19-editions/steps/03-edition-unknown/expected/rendered.txt (2)`, `19-editions/steps/09-floor-map-0-2/expected/diagnostics.txt (1)`, `19-editions/steps/09-floor-map-0-2/expected/rendered.txt (2)`, `19-editions/steps/14-restock/expected/commands/migrate.txt (1)`
- **una-by-example: `scripts`**, script-ref, 2: `scripts/test_patterns.py (4)`, `scripts/test_template2.py (3)`
- **website: `docs`**, md-mention, 1: `docs/site-map.md (9)`
- **website: `grammars`**, md-mention, 1: `grammars/una.tmLanguage.json (1)`
- **website: `scripts`**, md-mention, 1: `scripts/preview/fixtures/release-notes/0.4.0.md (4)`
- **website: `scripts`**, script-ref, 3: `scripts/preview/changelog.mjs (1)`, `scripts/preview/changelog.test.mjs (2)`, `scripts/preview/samples.mjs (1)`
- **website: `vendor/una-by-example`**, manifest, 15: `vendor/una-by-example/19-editions/exercises/1/answer`, `vendor/una-by-example/19-editions/mistakes/3`, `vendor/una-by-example/19-editions/steps/01-arrived`, `vendor/una-by-example/19-editions/steps/02-arrived-0-2`, `vendor/una-by-example/19-editions/steps/04-no-edition (no edition line)`, `vendor/una-by-example/19-editions/steps/05-edition-0-1`, `vendor/una-by-example/19-editions/steps/06-take`, `vendor/una-by-example/19-editions/steps/07-edition-0-2`, `vendor/una-by-example/19-editions/steps/08-floor-map`, `vendor/una-by-example/19-editions/steps/09-floor-map-0-2`, `vendor/una-by-example/19-editions/steps/13-shelf-counts-0-2`, `vendor/una-by-example/19-editions/steps/14-restock`, `vendor/una-by-example/19-editions/steps/18-arrived-moved`, `vendor/una-by-example/19-editions/steps/19-take-0-2`, `vendor/una-by-example/19-editions/steps/20-weak-0-2`
- **website: `vendor/una-by-example`**, md-mention, 17: `vendor/una-by-example/02-numbers/README.md (1)`, `vendor/una-by-example/04-kinds/README.md (1)`, `vendor/una-by-example/05-contracts/README.md (1)`, `vendor/una-by-example/07-failure/README.md (5)`, `vendor/una-by-example/09-loops/README.md (1)`, `vendor/una-by-example/10-collections/README.md (1)`, `vendor/una-by-example/11-packages/README.md (2)`, `vendor/una-by-example/15-concurrency/README.md (3)`, `vendor/una-by-example/16-memory/README.md (2)`, `vendor/una-by-example/17-information-flow/README.md (2)`, `vendor/una-by-example/19-editions/README.md (112)`, `vendor/una-by-example/19-editions/steps/03-edition-unknown/expected/diagnostics.txt (1)`, `vendor/una-by-example/19-editions/steps/03-edition-unknown/expected/rendered.txt (2)`, `vendor/una-by-example/19-editions/steps/09-floor-map-0-2/expected/diagnostics.txt (1)`, `vendor/una-by-example/19-editions/steps/09-floor-map-0-2/expected/rendered.txt (2)`, `vendor/una-by-example/19-editions/steps/14-restock/expected/commands/migrate.txt (1)`, `vendor/una-by-example/TEMPLATE.md (1)`
- **website: `vendor/una-by-example`**, script-ref, 2: `vendor/una-by-example/scripts/test_patterns.py (4)`, `vendor/una-by-example/scripts/test_template2.py (3)`
- **website: `vendor/una-docs`**, manifest, 96: `vendor/una-docs/files/docs/std/examples/builtin/bit_and`, `vendor/una-docs/files/docs/std/examples/builtin/bit_not`, `vendor/una-docs/files/docs/std/examples/builtin/bit_or`, `vendor/una-docs/files/docs/std/examples/builtin/bit_xor`, `vendor/una-docs/files/docs/std/examples/builtin/entries`, `vendor/una-docs/files/docs/std/examples/builtin/get`, `vendor/una-docs/files/docs/std/examples/builtin/has`, `vendor/una-docs/files/docs/std/examples/builtin/keys`, `vendor/una-docs/files/docs/std/examples/builtin/len`, `vendor/una-docs/files/docs/std/examples/builtin/remove`, `vendor/una-docs/files/docs/std/examples/builtin/saturating_add`, `vendor/una-docs/files/docs/std/examples/builtin/saturating_mul`, `vendor/una-docs/files/docs/std/examples/builtin/saturating_sub`, `vendor/una-docs/files/docs/std/examples/builtin/set`, `vendor/una-docs/files/docs/std/examples/builtin/shift_right`, `vendor/una-docs/files/docs/std/examples/builtin/to_i16`, `vendor/una-docs/files/docs/std/examples/builtin/to_i32`, `vendor/una-docs/files/docs/std/examples/builtin/to_i64`, `vendor/una-docs/files/docs/std/examples/builtin/to_i8`, `vendor/una-docs/files/docs/std/examples/builtin/to_int`, `vendor/una-docs/files/docs/std/examples/builtin/to_u16`, `vendor/una-docs/files/docs/std/examples/builtin/to_u32`, `vendor/una-docs/files/docs/std/examples/builtin/to_u64`, `vendor/una-docs/files/docs/std/examples/builtin/to_u8`, `vendor/una-docs/files/docs/std/examples/builtin/values`, `vendor/una-docs/files/docs/std/examples/builtin/with`, `vendor/una-docs/files/docs/std/examples/builtin/without`, `vendor/una-docs/files/docs/std/examples/builtin/wrapping_add`, `vendor/una-docs/files/docs/std/examples/builtin/wrapping_mul`, `vendor/una-docs/files/docs/std/examples/builtin/wrapping_shift_left`, `vendor/una-docs/files/docs/std/examples/builtin/wrapping_sub`, `vendor/una-docs/files/docs/std/examples/prelude/Clock`, `vendor/una-docs/files/docs/std/examples/prelude/Console`, `vendor/una-docs/files/docs/std/examples/prelude/Entry`, `vendor/una-docs/files/docs/std/examples/prelude/Env`, `vendor/una-docs/files/docs/std/examples/prelude/FileError`, `vendor/una-docs/files/docs/std/examples/prelude/Files`, `vendor/una-docs/files/docs/std/examples/prelude/Header`, `vendor/una-docs/files/docs/std/examples/prelude/Http`, `vendor/una-docs/files/docs/std/examples/prelude/HttpError`, `vendor/una-docs/files/docs/std/examples/prelude/Json`, `vendor/una-docs/files/docs/std/examples/prelude/JsonNumber`, `vendor/una-docs/files/docs/std/examples/prelude/KeyError`, `vendor/una-docs/files/docs/std/examples/prelude/Keys`, `vendor/una-docs/files/docs/std/examples/prelude/Nat`, `vendor/una-docs/files/docs/std/examples/prelude/Option`, `vendor/una-docs/files/docs/std/examples/prelude/Response`, `vendor/una-docs/files/docs/std/examples/prelude/Result`, `vendor/una-docs/files/docs/std/examples/prelude/abs`, `vendor/una-docs/files/docs/std/examples/prelude/append`, `vendor/una-docs/files/docs/std/examples/prelude/at`, `vendor/una-docs/files/docs/std/examples/prelude/bytes`, `vendor/una-docs/files/docs/std/examples/prelude/chars`, `vendor/una-docs/files/docs/std/examples/prelude/contains`, `vendor/una-docs/files/docs/std/examples/prelude/contains_text`, `vendor/una-docs/files/docs/std/examples/prelude/empty_map`, `vendor/una-docs/files/docs/std/examples/prelude/ends_with`, `vendor/una-docs/files/docs/std/examples/prelude/filter`, `vendor/una-docs/files/docs/std/examples/prelude/find`, `vendor/una-docs/files/docs/std/examples/prelude/first`, `vendor/una-docs/files/docs/std/examples/prelude/first_where`, `vendor/una-docs/files/docs/std/examples/prelude/fold`, `vendor/una-docs/files/docs/std/examples/prelude/is_digits`, `vendor/una-docs/files/docs/std/examples/prelude/is_empty`, `vendor/una-docs/files/docs/std/examples/prelude/is_ok`, `vendor/una-docs/files/docs/std/examples/prelude/is_some`, `vendor/una-docs/files/docs/std/examples/prelude/join`, `vendor/una-docs/files/docs/std/examples/prelude/map`, `vendor/una-docs/files/docs/std/examples/prelude/max`, `vendor/una-docs/files/docs/std/examples/prelude/min`, `vendor/una-docs/files/docs/std/examples/prelude/or_else`, `vendor/una-docs/files/docs/std/examples/prelude/parse_int`, `vendor/una-docs/files/docs/std/examples/prelude/parse_json`, `vendor/una-docs/files/docs/std/examples/prelude/quote_json`, `vendor/una-docs/files/docs/std/examples/prelude/replace`, `vendor/una-docs/files/docs/std/examples/prelude/set`, `vendor/una-docs/files/docs/std/examples/prelude/slice`, `vendor/una-docs/files/docs/std/examples/prelude/sort`, `vendor/una-docs/files/docs/std/examples/prelude/split`, `vendor/una-docs/files/docs/std/examples/prelude/starts_with`, `vendor/una-docs/files/docs/std/examples/prelude/sum`, `vendor/una-docs/files/docs/std/examples/prelude/to_int`, `vendor/una-docs/files/docs/std/examples/prelude/to_json`, `vendor/una-docs/files/docs/std/examples/prelude/to_lower`, `vendor/una-docs/files/docs/std/examples/prelude/to_upper`, `vendor/una-docs/files/docs/std/examples/prelude/trim`, `vendor/una-docs/files/docs/std/examples/prelude/trim_end`, `vendor/una-docs/files/docs/std/examples/prelude/trim_start`, `vendor/una-docs/files/docs/std/examples/std.testing/fake_hash`, `vendor/una-docs/files/examples/events`, `vendor/una-docs/files/examples/greenhouse`, `vendor/una-docs/files/examples/hello`, `vendor/una-docs/files/examples/journal`, `vendor/una-docs/files/examples/pantry`, `vendor/una-docs/files/examples/shortlinks`, `vendor/una-docs/files/examples/toolshelf`
- **website: `vendor/una-docs`**, md-mention, 194: `vendor/una-docs/files/CHANGELOG.md (106)`, `vendor/una-docs/files/README.md (6)`, `vendor/una-docs/files/crates/una-explain/explain/U0103.md (2)`, `vendor/una-docs/files/crates/una-explain/explain/U1002.md (1)`, `vendor/una-docs/files/crates/una-explain/explain/U2001.md (1)`, `vendor/una-docs/files/crates/una-explain/explain/U2002.md (1)`, `vendor/una-docs/files/crates/una-explain/explain/U2017.md (3)`, `vendor/una-docs/files/crates/una-explain/explain/U2018.md (2)`, `vendor/una-docs/files/crates/una-explain/explain/U2019.md (2)`, `vendor/una-docs/files/crates/una-explain/explain/U2020.md (2)`, `vendor/una-docs/files/crates/una-explain/explain/U2021.md (2)`, `vendor/una-docs/files/crates/una-explain/explain/U2022.md (3)`, `vendor/una-docs/files/crates/una-explain/explain/U2023.md (2)`, `vendor/una-docs/files/crates/una-explain/explain/U2024.md (2)`, `vendor/una-docs/files/crates/una-explain/explain/U2025.md (2)`, `vendor/una-docs/files/crates/una-explain/explain/U2026.md (2)`, `vendor/una-docs/files/crates/una-explain/explain/U2027.md (2)`, `vendor/una-docs/files/crates/una-explain/explain/U3012.md (2)`, `vendor/una-docs/files/crates/una-explain/explain/U3014.md (1)`, `vendor/una-docs/files/crates/una-explain/explain/U3015.md (1)`, `vendor/una-docs/files/crates/una-explain/explain/U3017.md (3)`, `vendor/una-docs/files/crates/una-explain/explain/U3018.md (2)`, `vendor/una-docs/files/crates/una-explain/explain/U3019.md (2)`, `vendor/una-docs/files/crates/una-explain/explain/U3025.md (1)`, `vendor/una-docs/files/crates/una-explain/explain/U3026.md (1)`, `vendor/una-docs/files/crates/una-explain/explain/U4003.md (1)`, `vendor/una-docs/files/crates/una-explain/explain/U4004.md (2)`, `vendor/una-docs/files/crates/una-explain/explain/U4005.md (2)`, `vendor/una-docs/files/crates/una-explain/explain/U4007.md (1)`, `vendor/una-docs/files/crates/una-explain/explain/U6004.md (2)`, `vendor/una-docs/files/crates/una-explain/explain/U6006.md (1)`, `vendor/una-docs/files/crates/una-explain/explain/U6009.md (1)`, `vendor/una-docs/files/crates/una-explain/explain/U7002.md (3)`, `vendor/una-docs/files/crates/una-explain/explain/U7007.md (1)`, `vendor/una-docs/files/docs/adr/0020-canonical-form.md (1)`, `vendor/una-docs/files/docs/adr/0021-packages-and-project-files.md (1)`, `vendor/una-docs/files/docs/adr/0032-runtime-details-left-open.md (2)`, `vendor/una-docs/files/docs/adr/0051-position-precise-labels-of-structural-prelude-functions.md (1)`, `vendor/una-docs/files/docs/adr/0056-memory-model.md (15)`, `vendor/una-docs/files/docs/adr/0057-fixed-width-integers.md (1)`, `vendor/una-docs/files/docs/adr/0060-recursive-kinds.md (3)`, `vendor/una-docs/files/docs/adr/0062-effect-polymorphism.md (2)`, `vendor/una-docs/files/docs/adr/0063-language-server.md (3)`, `vendor/una-docs/files/docs/adr/0065-structured-concurrency.md (3)`, `vendor/una-docs/files/docs/adr/0066-constraints-on-generics.md (7)`, `vendor/una-docs/files/docs/adr/0067-position-precise-result-labels-of-user-generic-functions.md (6)`, `vendor/una-docs/files/docs/adr/0068-printing-structured-values.md (2)`, `vendor/una-docs/files/docs/adr/0069-a-map-type.md (5)`, `vendor/una-docs/files/docs/adr/0070-text-operations.md (5)`, `vendor/una-docs/files/docs/adr/0073-json.md (7)`, `vendor/una-docs/files/docs/adr/0074-http-client.md (1)`, `vendor/una-docs/files/docs/adr/0075-label-variables-for-editable-bindings.md (1)`, `vendor/una-docs/files/docs/adr/0077-shared-types-in-the-checker.md (1)`, `vendor/una-docs/files/docs/adr/0078-redaction-across-outputs.md (15)`, `vendor/una-docs/files/docs/adr/0079-built-in-type-names-in-edition-0-2.md (9)`, `vendor/una-docs/files/docs/adr/0082-one-code-for-an-undeclared-operation.md (6)`, `vendor/una-docs/files/docs/adr/0083-a-stable-export-of-core-ir.md (1)`, `vendor/una-docs/files/docs/adr/0085-file-state-and-http-failure-labels.md (1)`, `vendor/una-docs/files/docs/adr/0086-host-text-that-is-not-utf-8.md (1)`, `vendor/una-docs/files/docs/adr/0089-checked-predicate-labels.md (1)`, `vendor/una-docs/files/docs/adr/0090-policy-call-failure-label.md (1)`, `vendor/una-docs/files/docs/adr/0092-conditions-on-allowed-effects.md (3)`, `vendor/una-docs/files/docs/adr/0093-authority-at-module-boundaries.md (1)`, `vendor/una-docs/files/docs/adr/0094-on-whose-behalf-an-operation-answers.md (3)`, `vendor/una-docs/files/docs/adr/0096-exact-rewrites-and-declaration-recovery.md (1)`, `vendor/una-docs/files/docs/adr/0098-a-via-function-whose-failure-reveals-nothing.md (4)`, `vendor/una-docs/files/docs/adr/0099-the-inferred-error-kind-follows-source-order.md (1)`, `vendor/una-docs/files/docs/adr/0100-failure-handling-on-code-that-cannot-fail.md (4)`, `vendor/una-docs/files/docs/adr/0102-a-fast-path-for-the-native-runtime-checks.md (1)`, `vendor/una-docs/files/docs/adr/0103-refined-elements-of-collections.md (14)`, `vendor/una-docs/files/docs/adr/0104-units-of-measure.md (7)`, `vendor/una-docs/files/docs/adr/0105-the-test-declaration.md (25)`, `vendor/una-docs/files/docs/adr/0109-profiles-app-and-systems.md (6)`, `vendor/una-docs/files/docs/adr/0111-arenas-and-index-based-graphs.md (2)`, `vendor/una-docs/files/docs/adr/0114-floating-point-f64.md (26)`, `vendor/una-docs/files/docs/adr/0116-long-running-programs.md (7)`, `vendor/una-docs/files/docs/adr/0117-concurrency-for-servers.md (2)`, `vendor/una-docs/files/docs/adr/0119-collections.md (5)`, `vendor/una-docs/files/docs/adr/0120-the-numeric-foundation.md (8)`, `vendor/una-docs/files/docs/adr/0121-the-terms-of-a-preview-edition.md (24)`, `vendor/una-docs/files/docs/adr/0122-ita-packages-and-the-registry.md (11)`, `vendor/una-docs/files/docs/adr/0123-http-servers.md (3)`, `vendor/una-docs/files/docs/adr/0125-canonical-soft-wrapping.md (3)`, `vendor/una-docs/files/docs/adr/0126-module-constants.md (5)`, `vendor/una-docs/files/docs/adr/0127-una-quality-foundation.md (2)`, `vendor/una-docs/files/docs/adr/0130-general-protocols-and-typestate.md (2)`, `vendor/una-docs/files/docs/adr/0131-unas-own-configuration-files.md (9)`, `vendor/una-docs/files/docs/adr/0137-const-and-var.md (11)`, `vendor/una-docs/files/docs/adr/0139-edition-numbering-follows-the-release-that-closes-it.md (10)`, `vendor/una-docs/files/docs/adr/0140-retiring-editions-0-1-and-0-2-before-1-0.md (67)`, `vendor/una-docs/files/docs/adr/0141-correctly-rounded-elementary-functions-of-f64.md (2)`, `vendor/una-docs/files/docs/adr/0142-data-driven-and-multi-step-tests.md (4)`, `vendor/una-docs/files/docs/features.json (5)`, `vendor/una-docs/files/docs/guide/configure/boundaries.md (1)`, `vendor/una-docs/files/docs/guide/configure/contracts.md (2)`, `vendor/una-docs/files/docs/guide/configure/escape-budget/checked-per-module.md (5)`, `vendor/una-docs/files/docs/guide/configure/ita/lock.md (1)`, `vendor/una-docs/files/docs/guide/configure/ita/manifest.md (2)`, `vendor/una-docs/files/docs/guide/configure/ita/migrate.md (4)`, `vendor/una-docs/files/docs/guide/configure/ita/publishing.md (1)`, `vendor/una-docs/files/docs/guide/configure/ita/serve.md (1)`, `vendor/una-docs/files/docs/guide/configure/labels/categories.md (7)`, `vendor/una-docs/files/docs/guide/configure/package/edition.md (20)`, `vendor/una-docs/files/docs/guide/configure/package/name.md (5)`, `vendor/una-docs/files/docs/guide/configure/package/profile.md (2)`, `vendor/una-docs/files/docs/guide/configure/package/version.md (4)`, `vendor/una-docs/files/docs/guide/configure/run/entry.md (5)`, `vendor/una-docs/files/docs/guide/configure/run/grants.md (6)`, `vendor/una-docs/files/docs/guide/configure/run/max_memory.md (1)`, `vendor/una-docs/files/docs/guide/configure/trusted/modules.md (5)`, `vendor/una-docs/files/docs/guide/configure/verification-lock.md (5)`, `vendor/una-docs/files/docs/guide/first-program.md (6)`, `vendor/una-docs/files/docs/guide/getting-started.md (1)`, `vendor/una-docs/files/docs/guide/known-limits.md (2)`, `vendor/una-docs/files/docs/guide/language/capabilities/capability.md (3)`, `vendor/una-docs/files/docs/guide/language/capabilities/handler.md (2)`, `vendor/una-docs/files/docs/guide/language/capabilities/host.md (11)`, `vendor/una-docs/files/docs/guide/language/capabilities/uses.md (3)`, `vendor/una-docs/files/docs/guide/language/capabilities/with.md (2)`, `vendor/una-docs/files/docs/guide/language/control-flow/for.md (8)`, `vendor/una-docs/files/docs/guide/language/control-flow/let-edit.md (6)`, `vendor/una-docs/files/docs/guide/language/control-flow/take.md (6)`, `vendor/una-docs/files/docs/guide/language/control-flow/together.md (7)`, `vendor/una-docs/files/docs/guide/language/control-flow/when.md (3)`, `vendor/una-docs/files/docs/guide/language/errors/attempt.md (3)`, `vendor/una-docs/files/docs/guide/language/errors/checked.md (9)`, `vendor/una-docs/files/docs/guide/language/errors/fail.md (2)`, `vendor/una-docs/files/docs/guide/language/errors/fails.md (10)`, `vendor/una-docs/files/docs/guide/language/errors/if-error.md (3)`, `vendor/una-docs/files/docs/guide/language/examples/example.md (3)`, `vendor/una-docs/files/docs/guide/language/examples/test.md (2)`, `vendor/una-docs/files/docs/guide/language/functions/ensures.md (7)`, `vendor/una-docs/files/docs/guide/language/functions/requires.md (5)`, `vendor/una-docs/files/docs/guide/language/information-flow/labels.md (3)`, `vendor/una-docs/files/docs/guide/language/information-flow/policy.md (7)`, `vendor/una-docs/files/docs/guide/language/information-flow/trusted.md (5)`, `vendor/una-docs/files/docs/guide/language/requirements/requirement.md (2)`, `vendor/una-docs/files/docs/guide/language/types/const.md (1)`, `vendor/una-docs/files/docs/guide/language/types/constraints.md (7)`, `vendor/una-docs/files/docs/guide/language/types/kind.md (8)`, `vendor/una-docs/files/docs/guide/language/types/predicate.md (3)`, `vendor/una-docs/files/docs/guide/language/types/units.md (1)`, `vendor/una-docs/files/docs/guide/language/types/where.md (5)`, `vendor/una-docs/files/docs/guide/syntax-reference.md (42)`, `vendor/una-docs/files/docs/guide/tasks-and-time.md (1)`, `vendor/una-docs/files/docs/guide/una-compact.md (2)`, `vendor/una-docs/files/docs/guide/una-for-agents.md (27)`, `vendor/una-docs/files/docs/release-notes/0.4.0.md (4)`, `vendor/una-docs/files/docs/release-notes/0.5.1.md (1)`, `vendor/una-docs/files/docs/release-notes/0.5.2.md (2)`, `vendor/una-docs/files/docs/release-notes/0.5.3.md (1)`, `vendor/una-docs/files/docs/release-notes/0.5.4.md (1)`, `vendor/una-docs/files/docs/security/advisories.md (10)`, `vendor/una-docs/files/docs/spec/01-lexical-structure.md (8)`, `vendor/una-docs/files/docs/spec/02-grammar.md (6)`, `vendor/una-docs/files/docs/spec/03-types.md (8)`, `vendor/una-docs/files/docs/spec/05-capabilities-and-effects.md (2)`, `vendor/una-docs/files/docs/spec/06-errors.md (2)`, `vendor/una-docs/files/docs/spec/07-information-flow.md (4)`, `vendor/una-docs/files/docs/spec/08-requirements-and-examples.md (1)`, `vendor/una-docs/files/docs/spec/10-static-semantics.md (5)`, `vendor/una-docs/files/docs/spec/11-dynamic-semantics.md (2)`, `vendor/una-docs/files/docs/spec/12-verification.md (1)`, `vendor/una-docs/files/docs/spec/13-diagnostics-and-abi.md (21)`, `vendor/una-docs/files/docs/spec/14-standard-library.md (10)`, `vendor/una-docs/files/docs/spec/15-canonical-form.md (2)`, `vendor/una-docs/files/docs/spec/17-memory-model.md (4)`, `vendor/una-docs/files/docs/spec/18-fixed-width-integers.md (1)`, `vendor/una-docs/files/docs/spec/19-structured-concurrency.md (4)`, `vendor/una-docs/files/docs/spec/20-constraints-on-generics.md (8)`, `vendor/una-docs/files/docs/spec/21-maps.md (2)`, `vendor/una-docs/files/docs/spec/22-text.md (1)`, `vendor/una-docs/files/docs/spec/23-json.md (2)`, `vendor/una-docs/files/docs/spec/24-http.md (2)`, `vendor/una-docs/files/docs/spec/25-units-of-measure.md (2)`, `vendor/una-docs/files/docs/spec/26-long-running-programs.md (1)`, `vendor/una-docs/files/docs/spec/27-tasks-and-time.md (2)`, `vendor/una-docs/files/docs/spec/29-numerics.md (9)`, `vendor/una-docs/files/docs/spec/30-packages.md (4)`, `vendor/una-docs/files/docs/std/README.md (2)`, `vendor/una-docs/files/docs/std/builtins.json (35)`, `vendor/una-docs/files/docs/std/listing.json (108)`, `vendor/una-docs/files/docs/std/reference.json (37)`, `vendor/una-docs/files/examples/events/README.md (1)`, `vendor/una-docs/files/examples/greenhouse/README.md (1)`, `vendor/una-docs/files/examples/hello/README.md (2)`, `vendor/una-docs/files/examples/journal/README.md (1)`, `vendor/una-docs/files/examples/pantry/README.md (2)`, `vendor/una-docs/files/examples/shortlinks/README.md (1)`, `vendor/una-docs/files/examples/toolshelf/README.md (1)`, `vendor/una-docs/files/examples/wordfreq/README.md (2)`, `vendor/una-docs/help/test.txt (1)`, `vendor/una-docs/help/una.txt (1)`, `vendor/una-docs/manifest.json (4)`
