# #3101: the read rule for unannotated lambda parameters

- Card: #3101, follow-up of #2793 (PR #2795, advisory UNA-SA-030). Lane S (an information-flow rule).
- Rule: `spec/07 §7` rule 2, the sentence that starts "likewise the labels that code reads of a lambda parameter without an annotation".
- Editions: the read rule applies in editions `0.3`, `0.4` and `0.5` only. Editions `0.1` and `0.2` keep the bind-time rule of #2793 exactly as it is on `main`. That code path is kept as is, not re-derived: `read_labels`, `UnsettledRead` and their check, now `Checker::settle_bound_reads`. The coordinator ruled this on 2026-12-14. It is the stricter choice, and it changes nothing that a stable edition accepts or rejects (`spec/13 §7`, ADR 0121).
- Status: design and code written on 2026-12-14 without a build. Every claim below about what the checker does after the change is a claim about the code as written. It is *tested* only once the conformance run of the last section passes.

## 1. The problem

#2795 holds each unannotated lambda parameter whose expected type holds a type variable to the type it had when it was bound, with unsolved variables counted as `public`. Any rise of such a variable afterwards is U4001 at the parameter, whatever the body does with it. That closes every leak the reviews of #2795 found, but it also refuses safe code. The common case is a `fold` started from `[]`:

```una
pub newest_first[T](items: List[T]) -> List[T] = items.fold(initial: [],
  step: fn(acc, x) -> concat([x], back: acc)
)
```

`acc` is bound as `List[W]` with `W` unsolved. The step then solves `W` to `T`, whose label `label(T)` is not `public`, so the bind-time rule refuses `acc`. Yet the body never computes a label from `W`: it only moves `acc` whole into a generic call. Three conformance programs that edition `0.3` and `0.5` accepted before v0.5.6 are refused since: `gate1_list_shapes`, `generic_fold_append` and `generic_result_summaries`. So are the Gate 1 scaffolds that copy `newest_first`.

## 2. The rule (editions `0.3` and later)

A rise is harmful only when some label computed from the variable before the rise is lower than the variable's final label. The checker therefore records reads instead of freezing the type at the binding.

1. **Watched variables.** When a lambda parameter without an annotation is bound and its expected type holds a variable, it becomes a watched parameter. The variables at the positions where it receives data are watched for it. These are every position except those under an odd number of function parameters, and every position of an argument of an invariant kind parameter, the parameters of function types inside it included (`Vars::watch_in`, `whole`; review 1, L1). A variable keeps every parameter that watches it (review 1, L2). Variables that later appear in a watched variable's value are watched too, links included, at the polarity they have there. A variable that occurs only where the lambda sends data, as `V` in `h: fn(V) -> Int`, is not watched. That matches #2795, where contravariant positions never failed.
2. **Reads.** Each time the checker computes a label from a watched variable, that is a read of it. A solved variable is read at its value then. An unsolved one is read as `public` at every position. Every label computation goes through one of these points in `Vars` and `Checker::labeled`:
   - **A solved variable replaced by its value**, in any resolution that keeps labels (`resolve_shape_in`, through `resolve_labeled`, `resolve_bound`, `resolve_labels` and `join`). Its labels then leave the variable: they are baked into the type being built.
   - **An unsolved variable left in the output of `Checker::labeled`.** Whatever computes a label from that output reads the variable as `public`.
   - **A lazy label `?v` settled into a label** (`settle_label`), with `v` unsolved. That is a read of `v` as `public`.
   - **`Vars::head`.** It returns a variable's value with its top labels.
   - **Unification that copies a solved variable's value into an unsolved variable** (`unify_shapes`). The copy keeps the labels of that moment.
   - **The binding itself.** It keeps the values of the variables solved then, so those are read, which is the rule of #2795 for them. It reads no variable that is unsolved then.
3. **Not reads.** A flow into a declared type (`flow_checked`) is not a read, because it is checked again with the final labels when the declaration ends (#2793). A resolution without labels (`Vars::resolve`) is not a read either. Unification that links two variables, or that solves an unsolved one, moves no label of a watched variable.

   The exemption holds only for a flow whose types hold a variable *node* (`Flags::var`), since only those are recorded and checked again. A type can reach a variable through a lazy label `?v` alone (`Flags::var_label`, no node). Two examples are the `Int` or `Bool` result of a call of a user generic function, raised by `summary::raise_at` with `Vars::label_of`, and a generic function used as a value. Such a flow is checked once. So `flow_checked` resolves it in the current mode, and settling `?v` there records the read (review 1, High, P1).

   Fix chosen: option (b), recording the read, rather than option (a), recording the flow again when it holds a lazy label. Reasons:
   - (b) reports at the parameter, with the annotation repair, as for every other read.
   - (b) changes nothing outside watched variables, so no program without an unannotated lambda parameter changes verdict, and editions `0.1` and `0.2` are untouched.
   - (b) keeps the three programs accepted: their flows of generic results go into parameters whose types are variables, so those flows hold a variable node and stay in `Off`.
   - (a) would report at the argument, and would re-check lazy-label flows in every declaration of every edition. That is a wider change, which a separate card can weigh for the non-lambda case. A type that keeps an unsolved variable as a variable keeps its labels lazy.
   **Found at the first build (cargo step).** With every resolution through `Checker::labeled` counted as a read, the three programs were still refused: binding a local (`push_local`), every inferred expression (`timing_value`) and each method call (`Checker::method`) resolved the receiver's type with labels, so an unsolved element variable was read as `public` at once. Those resolutions fall in three groups, each changed so that it reads only what it uses:
   - **Shape only.** A resolution that only tests the shape of a type, as the method dispatch of `decimal_method`, `float_method`, `map_method`, `seq_method`, `set_method`, `hash_map_method`, `hash_set_method`, `bit_set_method`, `bit_set_size`, `priority_method`, the field lookup of `Checker::method` and `expected_invariant`, runs in `Off` (`Checker::shape_labeled`); the labels are read, with `Checker::labeled`, only once the method or field applies.
   - **Labels the checker keeps for later analyses.** The timing analysis keeps labels of types (the reach label of ADR 0123 IF6 in `push_local`, `captured_value` and an operation's answer; the read of a local, `Event::Read`; a value computed, IF5 item 7) and the switch rule keeps a label for each call of a generic function (`GenericCall`). Their consumers run after every declaration is checked. For a type that holds a watched variable (`Vars::holds_watched`), the label is computed in `Off` and recorded again once the declaration ends with the final labels (`Checker::settle_timing`, `Checker::settle_switch_calls`): in place in the timing event, so the order of events is unchanged, and joined again into the reach, body and handler labels. Labels only rise, so the label recorded is the one the type has at the end, the same as if the parameter had been annotated.
   - **Top labels.** `labeled(ty).top_label()` read every variable of `ty`. `Checker::top_of` returns the same label and reads only the variables that decide it: the chain of variables at the top, through their values, and every variable a lazy label there names (`Vars::note_top`). So the `of` raise of a `fold` over an accumulator (`OfRaise::Top`) reads the list's top label, not its element variable.
   - **Hints.** The type arguments of an expected type given to a constructor as hints keep their unsolved variables (`Checker::labeled_keeping`, `ReadMode::Bind`): a solved variable copied into a hint is read, an unsolved one is not, since the hint keeps it and the flows it takes part in are checked as any other.

   Each of these sets `Off` only where the result is a shape or is recorded again with the final labels, which is I1(b) below. In editions `0.1` and `0.2` no variable is watched, so `holds_watched` is false, `shape_labeled` and `top_of` compute the same types and labels as before, and nothing changes there.
4. **The check.** Labels only rise, so only the first read of each variable matters. Once the declaration ends, each read variable's final type must flow into the type it had at that first read, as an argument flows into a parameter. The comparison is position by position, function results included. The variables inside that type take their final labels, since their own first reads bound them. If any flow fails, every parameter that shares the variable is U4001, once each, with its own repair. Annotating only the first could move the error to the next one, since the read may have gone through any of them (P8). Following every repair removes every error: an annotated parameter is not watched.
5. **The repair.** The U4001 names the type the parameter receives. Its repair is an exact edit that annotates the parameter with that type, such as `acc: List[T]` or `acc: List[secret Int]`. A plain symbolic label `label(T)` on a `T` position is left out, since writing `T` gives it; `show_annotation` clears the symbols once the starred and lazy ones have returned `None`.

   Refinements (ADR 0103, review 1, L3): `labeled` keeps the refinements of a refined element type, and `ShowLabeled` with `Written` writes a refined position by its name (`refined_display`). So a fold over `List[Pos]` gets `acc: List[Pos]`, which keeps `Pos`'s obligations. The repair is advice in words instead in these cases:
   - the type holds a label that no annotation can write (`label(T*)`, `?v`, a variable);
   - a refinement has no written name;
   - a position has more than one refinement, such as an alias and a range: a name writes only the last one, so an edit would drop the others (review 2);
   - an alias is declared in another module: the name is written without a module, so the edit would not resolve (U1001) (review 2);
   - an alias takes type arguments, as `NonEmpty[Int]`: the name leaves them out;
   - a function type carries refinements, which `ShowLabeled` does not print (`writable_refinements`).

   An edit that drops a refinement, or names one that does not resolve, is never offered.

## 3. Why this is sound

**Claim.** If the declaration is accepted, it is accepted with the parameter annotated with the type it receives, which is its final expected type.

**Argument.**
- Write `final(v)` for the final value of a watched variable `v`, and `r(v)` for its value at its first read. Labels only rise, so every read of `v` saw labels at least `r(v)`. The check gives `final(v) ⊑ r(v)` at every position, so every read saw exactly `final(v)`.
- A variable that no code read contributed no label to any computation. Every flow it took part in was recorded as unsettled and checked again with its final labels (#2793). Unification moved it without reading it.
- So every label the checker computed in the declaration from the parameter's type equals what it computes when the parameter is annotated with its final type. Every flow involving that type is checked at final labels.
- An annotated parameter is checked by the existing rules: the expected type flows into the annotation, and that flow is checked again once the variables are final (`spec/07 §7` rule 2, #2793). So the declaration as written passes every check the annotated declaration passes.

**Assumption I1, human-reviewed and not proven.** The argument needs every label the checker computes from a watched variable to pass one of the read points of §2. There are two ways a label leaves a variable:
- **A variable node,** resolved with labels through `Vars` (`resolve_shape_in`, `head`, the unification copy), or left unsolved in `labeled`'s output.
- **A lazy label `?v`** on a type that may hold no node at all (`Flags::var_label` without `Flags::var`), settled into a label by `settle_label`.

So I1 has two parts:
- **(a) No code computes a label from a type it did not resolve through `Vars` with labels.** A computation that skipped resolution would read a solved variable as `public`, and lose a lazy label: a bug of its own, whatever this card does.
- **(b) No resolution runs in `ReadMode::Off` unless its result is checked again with the final labels.** `Off` is set in three places:
  - `flow_checked`, only when a type of the flow holds a variable node (the High of review 1 was this part);
  - `Vars::resolve`, which erases every label, lazy ones included;
  - `settle_flows`, after the declaration is typed;
  - `Checker::shape_labeled`, whose result is used for its shape only;
  - `Checker::timing_label` and the generic calls of `switch_call`, only for a type that holds a watched variable, whose label is recorded again with the final labels (`settle_timing`, `settle_switch_calls`).

  `Checker::top_of` resolves in `Off` and then reads, with `Vars::note_top`, every variable that decides the top label it returns. `Checker::labeled_keeping` resolves in `Bind`, which reads every solved variable it replaces and keeps the unsolved ones as variables.

**The audit, by count.** Counted with `grep -E '\.(deep_label|top_label|every_label|sent_label|computed_label|argument_label)\('` over `crates/una-check/src/types/*.rs` without `*_tests.rs`, at head 2ccb70ea3. There are 149 calls:
- **36** are written inline on `self.labeled(..)` or `checker.labeled(..)`.
- **34** are in `ty.rs` and `unify.rs`: the label functions' own recursion, `combine`, and `settle_label` (which this card hooks).
- **79** others, each in one of these groups:
  - its input is a local bound from `self.labeled(..)`: `call.rs`, `set.rs`, `hash.rs`, `map.rs`, `priority.rs`, `seq.rs`, `bit_set.rs`, `dense.rs`, `stmt.rs` and `effects.rs`;
  - its input is a declared type, which holds no unification variable: `timing.rs`, `authority.rs`, `env.rs`, `between.rs`, and `call.rs:1685`;
  - it runs after the declaration is checked: `elab.rs`;
  - it reads a type that keeps the variable and joins a lazy `?v` label onto it, so the read happens later, when that label is settled: `summary.rs` `raise_at`. That settling is part (b).

  Review 1 counted 115 with a pattern that also took some of the inline or internal calls. The 36 inline calls go through `labeled` by construction.

**Part (b) by reading.** Every `set_mode(ReadMode::Off)` in the change: `flow_checked`, guarded by `checked_again`; `Vars::resolve`; `settle_flows`; `shape_labeled`; `top_of` (through `shape_labeled`, followed by `note_top`); `timing_label` and `switch_call`, each guarded by `holds_watched` and followed by a record to settle. Nothing else sets `Off`.

The reviewer should re-read both parts.

### The leak shapes of #2795's reviews

Each shape below is refused under the new rule, for the reason given. Each reason is a read that the old bind-time snapshot also refused, so the refusal stays.

| Shape (review) | The read | Why it is refused |
|---|---|---|
| Read in an operator, a condition, an interpolation or an equality, then a rise after the body (review 1: `pass_on(fn(x) -> x + 0)(s)`, m01 to n04) | `x + 0` computes `deep(V)` through `labeled`, with `V` unsolved: a `public` read | `V` ends `secret`, and `secret ⋢ public` |
| A lambda given for an `of` parameter (scout lead (a): `both(f: fn(x) -> x + 0, g: fn(n) -> s)`, inferred and declared `uses of`) | Every lambda binds its parameters in `Checker::lambda` before `inherited_lambda`, so `x` is watched, and `x + 0` reads `V` as above | `g`'s lambda, checked later, raises `V` |
| A parameter of function type whose result is the variable (review 2: `pass_fn(fn(h) -> if h(0) > 0 then 1 else 0)(fn(n) -> s)`, r02 to r04) | `V` is at a function result, a covariant position, so it is watched. `h(0) > 0` reads `V` at `Int` | The applied argument raises `V` to `secret Int`, and the comparison is at the result position |
| A rise hidden behind another labeled position (review 2: `Pair[V, secret Int]`, `p.a > 0`) | The read is per variable, not a deep label: `V` is read as `public` | `V` rises |
| A body that reads, then raises the variable itself (review 3: `"{x}"` then `[x, s]`, `sink2(x, b: s)`, `pick`, an `if` join, `sink(h, b: ...)`; run programs ry02, rx03, rw03) | `"{x}"` reads `V` unsolved, as `public`, before the list literal or the generic call solves it to `secret` | The first read is `public`, and labels only rise |
| A variable solved at the binding to another variable that rises later (review 4: q04, q04b, g16) | The binding reads the solved outer variable. The inner variable is watched through the value, and the body's read of the parameter reads it | The inner variable rises after that read |
| An accumulator started from a public value (`fold(initial: 0, ...)` over labeled values; the 17 cases of #2795) | The binding reads `A`, solved to `Int` | `A` rises: the rule of #2795, kept |
| Binding paths: a lambda in a kind constructor, a list, a record field, a nested lambda, a handler, `together for`, a `for` body (review 4, area 1) | All of them bind through `Checker::lambda` | As above |
| A lazy label into a declared type (review 1 of #3101, P1: `apply(fn(x) -> keep(n: same(x, b: 0)), a: s)`) | The flow of `same`'s `Int` result, labeled `?u`, into `keep`'s `n: Int` holds no variable node, so it runs in the current mode. Settling `?u` reads `V` at `Int` | `a: s` raises `V` to `secret Int`: U4001 at `x` |
| Annotated parameters (review 4, area 2) | Not watched. The expected type flows into the annotation, and that flow is checked again | Unchanged |

Unchanged and outside this rule:
- `o01`, a local raised after a read: the flow re-check refuses it, as before.
- `q11`, a local read before its variable rises, which is safe: locals are not watched.

### What becomes accepted

- A rise that no read saw.
- An unannotated `fold` accumulator started from `[]` whose step only moves values whole (`append`, `concat`, `fold` with a step that appends).
- A parameter passed through to a `secret` result, as in `both_secret(f: fn(x) -> x, g: fn(n) -> s)`.
- A parameter of function type that the body never calls or inspects.

Each of these is the declaration checked as if the parameter were annotated (§3).

Some safe bodies are still refused:
- A read through `labeled` counts every label of the type it returns, even when the code uses only some of them; only the sites that use the top label alone read less (`top_of`). So `hs.len` of `hs: List[fn(Int) -> V]` reads `V` and is refused (case `generic_fn_result_param_conservative`), as are `h`'s results when `h(0)` is computed (the call's label reads the whole function type).
- Unification that copies a solved watched variable's value reads it.

Annotating the parameter repairs most of these. For `counted` the annotation `hs: List[fn(Int) -> secret Int]` is refused in turn at the argument `fn(n) -> s`, as measured at the cargo step: the repair offered there does not by itself make `counted` accepted, which is a gap of the repair, not of soundness. A finer read, by position, is future work and is not needed for any program known to be refused.

**New refusals ⊆ old refusals** (in `0.3` and later; `0.1` and `0.2` are unchanged). Every read happens at or after the binding, so a read's labels are at least the binding's. So `final ⋢ read` implies `final ⋢ bound`. No program that v0.5.6 accepts is refused by this rule. That is the argument; the corpus run confirms it.

## 4. The checker change

**Edition gate.** `Checker::lambda` reads `self.edition()`, as the other edition-gated checks in `una-check` do (`authority.rs`, `call.rs`):
- below `Edition::V0_3`, it runs the code of `main` unchanged: `labeled`, then `read_labels`;
- from `0.3`, it watches.

A declaration has one edition, so it records only one of the two. `settle_flows` runs `settle_bound_reads`, the loop of `main` moved into its own function unchanged, and then `settle_reads`. In a declaration of `0.1` or `0.2` no variable is watched, so every new hook returns at its first test (`!self.watching`). The modes change nothing there.

**Where it runs.**
- `Checker::lambda` (`expr.rs`) watches the parameter's expected type, then resolves it for the binding in `ReadMode::Bind`.
- `Vars` (`unify.rs`) records the reads at its label-keeping resolution points:
  - `note_chain` in `resolve_shape_in`, `head` and `unify_shapes`;
  - `note_unsolved` in `resolve_labels` and `settle_label`.
- `Checker::labeled` (`flow.rs`) records the unsolved variables left in its output.
- `Checker::settle_flows` (`flow.rs`) runs `settle_reads` after the flows are checked again, from `Checker::finish`. From there on the mode is `Off`, so `settle_raises` and the recording of types read nothing.
- `flow_checked` and `Vars::resolve` run in `ReadMode::Off`.

**Data.**
- `Vars.watched: Vec<Vec<usize>>`, by variable: the indices of every watched parameter that shares it, in binding order.
- `Vars.watched_whole: Vec<bool>`: whether the variable was met inside an invariant kind argument.
- `Vars.watching: bool`, the fast path when nothing is watched.
- `Vars.reads: RefCell<BTreeMap<usize, FirstRead>>`: the first read per variable, with its value then (`None` when unsolved). It is deterministic, since it is a `BTreeMap`.
- `Vars.mode: Cell<ReadMode>`.
- `Checker.watched_params: Vec<WatchedParam>`: span, name and expected type. It replaces `unsettled_reads`, and `UnsettledRead` and `read_labels` are gone.

**Complexity.**
- **Watching.** A variable's value is walked once per parameter that shares it, plus once more when it is first met inside an invariant kind argument: O(P × N) over the declaration for `P` parameters sharing a variable, O(N) when none is shared, which is the usual case.
- **Reads.** A resolution that meets no watched variable costs O(1) extra per variable met, or nothing when none is watched. A read of a watched variable costs O(log V) for the `BTreeMap`. `note_unsolved` costs O(S) for the nodes of the output that hold a variable, and only when some variable is watched. The flags make it skip every subtree without a variable.
- **Settle.** One `labeled` and one `violation` walk per read variable: O(V × (S + log D)). That is the order of #2795's settle, which was per parameter.
- **Space.** O(V) for the variables and reads, and the values are shared nodes.
- **No quadratic path.** A resolution is not repeated per read, and per variable only the first read is kept.

**Exact cases.**
- **Must refuse.** These are kept unchanged: every refused case of #2793, `generic_fn_result_*` at 0.5, `_0_3` and `_0_1`, including the `read_*`, `of_lambda_read`, `fn_param_*`, `param_bound_raise*` and `_run_*` cases, and the 17 cases that gained a U4001 at a `fold` accumulator. Their verdicts are expected to stay. The extra U4001 at accumulators that no code reads may go away; each such change is judged when the run shows it.
- **Accepted twins.** Existing: `generic_fn_result_direct_controls_ok`, `_of_lambda_controls_ok`, `_fn_param_controls_ok`, `_param_bound_raise_controls_ok`, `_for_loop_controls_ok`, `_conservative_repaired`. New: `generic_fn_result_param_transparent` (0.5) and `_0_3`. They hold, for each leak shape, the same program without the read: a raise without a read, a parameter passed through, a parameter of function type never called, and the `fold` from `[]` over labeled elements and inside a generic function.
- **Review 1 of #3101.** `generic_fn_result_param_lazy_label` (0.5) and `_0_3` must refuse P1: U4001 at `x`, 12:43. Their accepted twins are `generic_fn_result_param_lazy_label_controls_ok` (0.5) and `_0_3`: the same lambda over a public value, and an annotated `secret Int` parameter.
- **Must accept again.** `gate1_list_shapes` (0.3), `generic_fold_append` (0.3) and `generic_result_summaries` (0.5), each now `-- expect: ok`.
- **Still refused in the stable editions.** These are new, and each copies the program of `main` with `main`'s expectations:
  - `gate1_list_shapes_0_1` and `_0_2`: U4001 at the accumulators of `newest_first` and `ranked_by`;
  - `generic_fold_append_0_1` and `_0_2`: U4001 at the accumulators of `reversed` and `collected`.

  `generic_result_summaries` is written in edition `0.5` (`const`), and edition `0.1` has no result summaries. Its helpers `newest_first` and `ranked_by` are the ones the `gate1_list_shapes` twins pin.
- **Narrowed.** `generic_fn_result_param_conservative` keeps only `counted` (`hs.len`), which is still refused. `passed` and `collected` moved to `generic_fn_result_param_transparent`.

## 5. To build and run (not run here)

The code is not compiled. After 09:30 on 2026-12-14, in the worktree, with `eval "$(scripts/z3-library.sh --export)"`, do the following.

1. Run `cargo build -p una-cli`, and fix compile errors only where they do not change the design.
2. Run `cargo test -p una-cli --test conformance` and `--test editions`. The editions test compares `0.3` with `0.4` and `0.4` with `0.5`, and all three use the read rule, so no expected difference is added. Then:
   - the `_0_1` and `_0_2` twins must refuse at exactly `main`'s places;
   - the three programs must be accepted at their editions;
   - Every failure in the must-refuse cases above is a finding: report it, never edit it away.
   - For changed U4001 lines at `fold` accumulators in the 17 cases of #2795, check each one: the U4001 must go away only where the step reads nothing.
   - If any of the three programs is still refused, find the read site that fires and judge whether it is a read (§2).
3. Run `cargo test -p una-check`. The unit test `lambda_bodies_keep_the_labels_they_assume_for_their_parameters` (`crates/una-check/tests/flow.rs`) may change its U4001 at `total`.
4. Re-run the probes of #2795's reviews (`adv5`, `adv6`, `adv7`, `adv8` sources, if still present) at 0.5 and 0.3. Every leak must stay refused, and the accepted controls must stay accepted.
5. Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` and `cargo test --workspace --locked`.
6. Check the Gate 1 scaffold helper `newest_first` (the nested `fold` form in una-bench). At 0.1 it must still be refused, as on `main`. At 0.3 and later it is expected to be accepted.
7. Check that following the repair literally removes the U4001, on `generic_fn_result_param_conservative`: write `hs: List[fn(Int) -> secret Int]`.
