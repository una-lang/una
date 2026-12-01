# 0112. Eliding the run-time checks the verifier proves

- Status: Accepted
- Date: 2026-10-15
- Deciders: Una project (accepted on 2026-10-15)
- Resolves: issue #737
- Target: the release backend of ADR 0106 only. `una build` without `--release` (Cranelift, ADR 0055) keeps every check. No edition changes: elision is not observable for a correct proof (`spec/16 §4`).
- Amends: `spec/16 §4` rule 2, the build report's `native` section (`spec/13 §6`), `docs/release-gates.md` §2.

## Context

The native backend keeps every run-time check of the interpreter's semantics. ADR 0106 rule RB-3 says a check leaves a release build only where the verifier proved it unneeded, before C is emitted and recorded in the build report, and names this decision as the place that says how. ADR 0107's Gate 2 table expects the largest remaining arithmetic cost to be the tagged `Int`: an overflow branch and a promotion path on every operation, up to about 1.3x on loops of unrefined `Int` arithmetic. ADR 0109 gives `systems` packages a proven `overflow` obligation on every `Int` operation, so that this decision can drop the promotion path there.

What the verifier proves today, and what the executable checks, are two different lists:

- **Every obligation of a built program is proven.** `una build` checks the package at tier 1 (`spec/16 §1`), and an obligation that is refuted or unknown is an error (`spec/12 §6`: U5001, U5002), so no executable exists while one is. A program's `division`, `overflow`, `precondition` and other obligations are therefore all proven when it is built.
- **Most run-time checks have no obligation behind them.** The executable's checks are:
  - **arithmetic:** the tag test and promotion path of each `Int` operation (`spec/16 §4` rule 2), which no obligation covers outside `systems` (ADR 0109); the overflow test of each fixed-width operation and narrowing conversion, whose `overflow` obligation is proven (`spec/18 §3`); and the zero-divisor and `MIN / -1` tests of division and remainder, whose `division` obligation is proven;
  - **memory safety:** the handle checks of ADR 0107 rule 2 (bit, index, layout and generation), the bounds of an inline element access (ADR 0107 rule 5) and the bounds that runtime functions check;
  - **resources and concurrency:** the call depth, the stack, the memory budget and cancellation (ADR 0102), which depend on run-time limits and other tasks, not on the program's values;
  - **control:** the abort after the last arm of a `when` (the `exhaustive` obligation, `spec/09`);
  - **escapes:** `checked`, the program's own run-time check (`spec/03`), counted by the escape budget.

The constraints are those of ADR 0106 and ADR 0107: soundness is never traded for speed; a verifier bug must stay a wrong answer and never become undefined behavior or a memory-safety bug; and native equals the interpreter.

## Decision

### 1. Scope (EL-1)

Elision happens in release builds only, in the C that ADR 0106 emits, before it is emitted (RB-3).

- `una build` without `--release` keeps every check, and so does the interpreter. A Cranelift executable is the fully checked reference of every release executable.
- `una build --release --no-elision` builds a release executable with every check, for audit and for the gates below. It runs no elision query, so it depends on the solver no more than tier 1 does, and its report has `elided` empty. With and without elision, a program gives the same output, failures, trace and exit code (the `elision-equivalence` gate); the executables and the reports differ, at least in `elided`.

### 2. Which checks (EL-2)

A check may be elided only when, should the proof that elides it be wrong, the operation that remains is defined at every input and its effect is a wrong value: never undefined behavior, never a read or write out of bounds, never a lost failure of a resource or a capability. This is ADR 0106's rule RB-3a: a false proof of a bounds, handle or stack check would be a memory-safety bug, not a wrong answer, so those checks are never elided on the solver's word alone (§9). Two kinds meet it:

- **The `Int` promotion path.** For `+`, `-`, `*` and unary `-` on `Int` (and on a measured `Int`, ADR 0104), when the exact result is proven in the tagged range, -2^62 to 2^62 - 1, **and** each operand is proven in that range. The operand condition matters: an operand that came in large from an entry point (ADR 0109 rule 3) is held promoted, and a result proven small, as `x - x`, says nothing about it. The operation then becomes the machine operation on the untagged 64-bit values, in the unsigned form of RB-7, and the result is retagged as `((uint64_t)r << 1) | 1`, an unsigned shift. The elided path never retains or releases an operand, so a wrong operand proof can at most leak a promoted value, never free one twice.
- **The canonical representation (EL-2a).** A proof about an operand's value says something about its representation only if every `Int` whose value lies in the tagged range is held tagged. So the runtime keeps that invariant: every arbitrary-precision result is normalized to the tagged form when it fits, and so is every value that enters at an entry point (`to_int`, `parse_int`, JSON's `Number`, a host operation; ADR 0109 rule 3). A debug build asserts it at each of them, and a test feeds a small value through each entry point and checks that it arrives tagged. Elision is not enabled before this invariant is enforced.
- **The fixed-width overflow test.** For an operation or a narrowing conversion on a fixed-width type whose `overflow` obligation is proven (`spec/18 §3`). The operation becomes the wrapping operation of its width, in the unsigned form of RB-7.

Every other check stays, for a stated reason:

- **Division and remainder** keep their zero-divisor and `MIN / -1` tests. In C, both cases are undefined behavior, so a wrong proof there would not stay a wrong value (RB-2); and the test is one predictable branch beside a division. The sign correction of the Euclidean remainder is not a check, and RB-7's unsigned form already removes it where the dividend is proven non-negative.
- **Memory-safety checks** (handles, inline bounds, runtime bounds) stay, always. They protect against bugs of the code generator and the runtime as much as against wrong values, which no proof about the source covers (ADR 0107 rule 2, Alternative A). So a verifier bug can never reach memory.
- **Resource and cancellation checks** stay. Their limits are run-time values (`--max-depth`, `--max-memory`, the stack budget) and other tasks' state, not facts about the program. Hoisting them to an earlier point would move where a run aborts, which is observable.
- **The abort after the last arm of a `when`** stays: it is cold, and its only removal form, `__builtin_unreachable`, is excluded by RB-7.
- **`checked`** stays: it is the program's own check, which the program asked for and the escape budget counts.

A later kind needs its own amendment of this record, which shows its remaining operation defined at every input and its effect, under a wrong proof, a wrong value only.

### 3. The proof behind each elision (EL-3)

Each elided check is tied to one proof, and only these count:

- **A proven tier-1 obligation at the site.** A fixed-width operation's `overflow` obligation; in a `systems` package, an `Int` operation's `overflow` obligation (ADR 0109 rule 3).
- **An elision query, for `Int` outside `systems`.** No obligation covers an `Int` operation of an `app` package. A release build generates, for each such operation, one query with the same encoding as a `systems` `overflow` obligation at that site, and one for each operand's range. These queries are **advisory**: a proven answer elides the check; a refuted or unknown answer keeps it. They never give a diagnostic and never change what the package accepts:
  - a malformed elision query, an encoder error on one, or a solver crash keeps the check, is counted in the report (`native.elision_errors`), and never fails a build that would otherwise succeed;
  - they appear nowhere in the report's obligations; an elision query shows only as the cache key of an `elided` entry.

  A debug build, `una check` and `--no-elision` do not generate them.
- **A refinement that bounds a value** (`spec/16 §4` rule 2) is how an operand is proven in range: it is part of the query's hypotheses, as for any obligation.

The check stays wherever the proof is missing: an unknown answer, a query outside the encoding, or an operand not proven in range. Nothing defaults to elision.

### 4. The proof cache (EL-4)

A cached answer counts as it does for every obligation (`spec/12`, ADR 0064): only with its HMAC tag verified under the user's key and its key computed from the current lock and the exact query text. An unreadable entry is solved again.

**Deterministic limits.** An elision query runs under the solver's deterministic resource limit, the `step_budget` of `verification.lock` (`(set-option :rlimit …)`, `spec/12 §6`), so the same inputs always give the same answer and the same elided set. The wall-clock guard stays only as an outer safety net: an elision query that hits it fails the release build (U8001, "the solver hit its wall-clock guard on an elision query; build again, or with `--no-elision`"), never changing what the build emits. So elision depends only on the sources, `una.toml`, `verification.lock` and the solver, and two release builds of one commit give the same `elided` and the same bytes, with no exception in the `reproducible` gate.

### 5. The record (EL-5)

The build report's `native` section gains `elided`: one entry per elided check, with its site (`file:line:col`), its kind (`int-promotion` or `fixed-overflow`), and the proof that elided it: the obligation's id (`spec/13 §2`) or, for an elision query, its cache key, with the status `proven`.

Before the C compiler runs, `una build --release` compares three sets, each computed independently of the others:

1. **The required checks:** every check site that Core IR calls for, enumerated by a pass over Core IR that is separate from the emitter;
2. **The present checks:** the checks the emitted C contains, read back from the C itself, where the emitter writes each check through a marker that names its site (a named check macro or call per site);
3. **The elided checks:** `native.elided`.

It requires the first to equal the union of the other two, and the other two to be disjoint. Anything else, a check the emitter dropped by a bug as much as an elision without an entry, is U8001, and no executable is written. No flag, environment variable or build mode skips this comparison, `--no-elision` included, where the third set is empty. So the report lists exactly the checks that are absent, never more and never fewer.

### 6. With ADR 0106 (EL-6)

- **Before the C.** A check is elided before C is emitted (RB-3). The C compiler is never told a fact it could use to delete another check.
- **Defined forms only.** The remaining operation uses RB-7's forms: unsigned arithmetic of the width, converted back. `__builtin_assume`, `__builtin_unreachable` and `restrict` stay excluded. A wrong proof gives a wrong value, which the equivalence gates below catch where they reach it.
- **No weakened neighbor.** An elision never changes another check's operands (RB-3): a bounds check, a division test or a conversion check on the result of an elided operation reads the same value it would read with the check present.
- **`check-survival`.** Its triggers are of two sorts:
  - **Una programs** for the `Int` promotion path: an `app` package whose elision query at the trigger's site is unproven, so the check is kept and fires.
  - **Harness builds** for the fixed-width overflow and division kinds: an accepted program can never reach them, since their obligations are proven or the program is not built, so, like the stale-handle kind (ADR 0106, G2), the trigger is a test build that keeps the check present and feeds the failing values directly, showing that it fires in the shipped configuration.

  The gate reads each trigger's build report and requires `elided` to hold no entry at the trigger's site. Its canary (a check removed by hand) still makes it fail, with or without elision.

### 7. Trust (EL-7)

An elided check's guarantee rests on the verifier: the encoding of `spec/12 §2`, the generator of the query, the pinned solver of `verification.lock`, and the proof cache's integrity. For the elided checks, these join the trusted base. The build report says so: each entry of `native.elided` names the proof it rests on, and a non-empty `elided` means the executable trusts the verifier at those sites. `--no-elision` takes them out of the trusted base again.

The cost of a wrong proof is bounded by EL-2: a wrong value, the value a wrapping machine operation gives, where the interpreter would have promoted or aborted. Never undefined behavior and never a memory access out of bounds, since no memory-safety check is ever elided.

### 8. Gates and tests

- **`elision-equivalence`** (a release gate): every runnable program of the equivalence suite (ADR 0055 NB-4), built for release with and without elision, gives identical output, failures and trace, and the same as the interpreter.
- **`elision-record`** (a release gate): over the conformance suite and the examples, EL-5's three-set comparison holds, and each entry's proof is `proven` in the report's obligations or in the cache. Its canary: a test build of the emitter that drops one check without recording it must give U8001.
- **Per kind:** for `int-promotion` and `fixed-overflow`, a program whose proof holds (the check is elided, and listed) and its twin whose proof fails (the check stays, and is not listed); and a program with an operand from an entry point, whose check stays though its result is proven in range.
- **A wrong proof stays defined:** a test build that marks one refuted `overflow` obligation proven builds an executable that computes the wrapped value, and the `sanitize` gate's flags report nothing on it.
- **Advisory failures:** a forced malformed elision query gives a successful build with that check kept and counted in `elision_errors`.
- **The canonical representation:** a small value through each entry point arrives tagged (EL-2a).
- **Determinism:** two release builds of one commit, with a cold cache and with a warm one, give the same `elided` and the same bytes.
- **Scaling:** a module with 10, 100 and 1,000 `Int` operations: the number of elision queries is linear, and a rebuild with a warm cache solves none.

### 9. What would unlock bounds elision later (#66)

Bounds checks are the next candidates: an index proven below a length. RB-3a keeps them until a proof carries an unsat certificate that a small kernel checks (#66, "proof certificates checked by a small kernel"). That decision is not taken here. For bounds elision, it would need at least:

- **A certificate per elided bounds check.** The solver produces a proof object for the unsat answer of the exact query, in a format a small checker can read (Alethe or LFSC, as cvc5 emits them, or Z3's proof terms after a translation). The release build stores it next to the record entry of EL-5.
- **A small, separate kernel.** A checker of the certificate format, small enough to review in full and with no dependency on the solver, in the trusted base in place of the solver. Without a certificate, or with one it rejects, the check stays.
- **A trusted link from the site to the query.** The certificate proves the query unsat; something must also show that the query states the site's check, `0 <= i and i < length(xs)` under the path's facts. That link is the encoding of `spec/12 §2`. Either it stays trusted, and is named so, or the kernel re-derives the bounds goal from the Core IR site in a form small enough to review.
- **Handles stay.** A handle check (ADR 0107 rule 2) guards against bugs of the code generator and the runtime, which a proof about the source cannot cover. A certificate does not unlock it.
- **Stack and resource checks stay.** Their limits are run-time values, not facts of the program.

Each of these would be its own amendment of this record, after #66's decision.

### 10. Complexity

One elision query per `Int` operation of an `app` package and one per operand, in release builds only: linear in the size of the program, each a quantifier-free query of the size of a fixed-width `overflow` query. The proof cache makes a rebuild cost one lookup per query. The record's comparison is linear in the number of checks. No pass becomes quadratic.

## Consequences

- Arithmetic whose range the verifier proves runs as machine arithmetic in release builds: the `Int` promotion path and the fixed-width overflow branch leave exactly the sites where a proof holds. This is the remaining arithmetic cost of ADR 0107's Gate 2 table. Its effect on the bar is an estimate until the implementing pull request measures it with the kernels of ADR 0106 and ADR 0107.
- The verifier joins the trusted base of release builds for the elided checks, recorded in the report and removable with `--no-elision`.
- Release builds of `app` packages run more queries; the cache bounds the cost of rebuilds.
- Memory-safety, resource, cancellation and division checks stay in every build. Removing any of them needs a new decision that meets EL-2.

## Alternatives considered

**A. Elide every check that a proven obligation covers, memory checks included.** More speed on bounds-heavy code. Not chosen: a bounds or handle check guards memory against bugs of the code generator and the runtime too, which no proof about the source covers, and with it gone a verifier bug becomes a memory-safety bug (ADR 0107 rule 2).

**B. Elide in debug builds as well.** Not chosen: the Cranelift build is the fully checked reference, and keeping it whole makes every release build comparable to it.

**C. Tell the C compiler the proven facts with `__builtin_assume` instead of removing checks.** Not chosen: RB-7 of ADR 0106 excludes forms whose false premise is undefined behavior.

**D. Make an `Int` overflow an obligation in every package.** Not chosen here: an unprovable obligation would reject programs that run today. That is the `systems` profile's choice (ADR 0109), which a package makes; this decision keeps `app` acceptance unchanged, with advisory queries.

**E. Hoist resource checks out of loops.** Not chosen: it moves the point where a run aborts on a limit, which is observable, and the limits are run-time values.

**F. Elide the division tests where the divisor is proven nonzero.** Not chosen: in C, a zero divisor or `MIN / -1` is undefined behavior, so a wrong proof would not stay a wrong value; the test is one predictable branch.

**G. Elide bounds checks on a proven index now.** Not chosen: under RB-3a, a false unsat for a bounds goal is a read or write out of bounds, and nothing checks the solver's answer today. §9 states what #66 would need.

## Amendment (2026-10-31): check elision without emitted C (#1309)

ADR 0106's amendment of 2026-10-31 withdraws the C-emitting backend. The release path of `una build --release` becomes Una's own optimizing code generation over Core IR, inside `una`, under that amendment's requirements RP-1 to RP-10, and its design is a separate record (#1305). This record was written against the emitted C: where elision happens, how the present checks are read back, and some of its reasons, are stated in terms of C. This amendment restates each of those parts for the release path. It changes no rule on which checks may be elided, and it chooses no representation, pass or algorithm of the code generator; those are the design record's (ADR 0106's amendment, OQ-1 to OQ-4).

### What stands unchanged

- **EL-2, EL-2a and RB-3a.** Only the `Int` promotion path (result and operands proven in the tagged range, on the canonical representation of EL-2a) and the fixed-width overflow test (its `overflow` obligation proven) may be elided. Division and remainder tests, memory-safety checks (handles, inline bounds, runtime bounds), resource and cancellation checks, the abort after the last arm of a `when`, and `checked` always stay. A later kind still needs its own amendment of this record.
- **EL-3, EL-4 and EL-7:** the proofs that count, the advisory elision queries, the proof cache and its deterministic limits, and the trust each elision rests on.
- **`una build --release --no-elision`:** a release executable with every check, built by the same release path, running no elision query, with `elided` empty. The `elision-equivalence` gate keeps its meaning: with and without elision, a program gives the same output, failures, trace and exit code, and the same as the interpreter.
- **§9** (what would unlock bounds elision) and **§10** (complexity).

### Terms

In this amendment, the **release representation** is any representation of a package that the release path builds between Core IR and the machine code it writes, whatever the design record makes it (one or several, or none beyond Core IR). The **machine code** is the object the release path writes, before linking. Every operation of each is defined at every input (RP-5).

### Restatements, by section

1. **Target (the record's header) and Context.** "The release backend of ADR 0106" reads as the release path of ADR 0106's amendment, §3. "Before C is emitted" reads as "before machine code is generated", as ADR 0106's amendment, §2, states RB-3: no optimization removes or weakens a check that the Cranelift build makes, except where this record elides it on a proof, before code generation, recorded in the build report.

2. **EL-1, where elision happens.** Elision happens in release builds only, before machine code is generated, at a point of the release path where every check still carries the Core IR site it came from: on Core IR itself or on the release representation. Which of these is the design record's choice. Wherever it is applied, each elision is decided by EL-2 and EL-3 for one Core IR check site, and is the one entry of `native.elided` for that site. `una build` without `--release` and the interpreter keep every check, as before.

3. **EL-2, the remaining operation (RB-7's forms).** Where the record says "in the unsigned form of RB-7", it means an operation that ADR 0106's amendment keeps under RB-7 and RP-5: defined at every input, with a wrong proof giving a wrong value.
   - **The `Int` promotion path.** The remaining operation is the 64-bit operation modulo 2^64 on the untagged two's-complement values (wrapping addition, subtraction, multiplication and negation), and the result is retagged by a logical left shift by one of its 64-bit pattern, with bit 0 set. Both are defined for every input, in every representation of the release path; neither has a case that a later pass may treat as impossible. The text `((uint64_t)r << 1) | 1` states this retagging in C, and is read so.
   - **The fixed-width overflow test.** The remaining operation is the wrapping operation of the type's width (modulo 2^w, read back in the type's signedness), and a narrowing conversion is the truncation to the width's bit pattern, read back in the target type.
   - The elided path still never retains or releases an operand.

4. **EL-2, the reason division and remainder keep their tests.** The rule is unchanged: the zero-divisor and `MIN / -1` tests stay, and Alternative F stays rejected. The reason "in C, both cases are undefined behavior" is restated: under RP-5, no representation of the release path has an operation that is undefined at some input, so a division without its tests would have to define both cases itself; and the machine instructions do not give a wrong value for them on every target: on x86-64, `idiv` raises a divide-error exception for a zero divisor and for `MIN / -1`, which ends the process with neither a wrong value nor the interpreter's failure (on AArch64, `sdiv` returns 0 and `MIN` without a trap). A wrong proof there would therefore not stay a wrong value, which EL-2 requires, and the test costs one predictable branch beside a division. The sign correction of the Euclidean remainder is not a check: RB-7's defined form (the unsigned remainder, where the dividend is proven non-negative, as ADR 0106's measurement shows) removes it there.

5. **EL-2, the abort after the last arm of a `when`.** The rule is unchanged: the abort stays. The reason "its only removal form, `__builtin_unreachable`, is excluded by RB-7" reads: its only removal form would be an "unreachable" construct, which RP-5 excludes from every representation of the release path.

6. **EL-5, the record and the three sets.** "Before the C compiler runs" reads as "before the release path writes the executable". The three sets stay as written, each computed independently of the others:
   1. **The required checks:** every check site that Core IR calls for, enumerated by a pass over Core IR that is separate from the passes of the release path that place, move or remove checks.
   2. **The present checks:** the checks that the code the release path generates contains, read back from that code: from the release representation at the last point where each check is still identifiable by its site, or from the machine code. They are read by a pass separate from the code generator's passes, never from the code generator's own account of what it emitted. Each check carries what names its site down to that point, as the emitter's marker did in the C. How a check carries its site, and at which point the set is read, is the design record's choice; any pass after that point MUST be one that cannot remove or merge a check (RP-4), and `check-survival` and its canaries cover it.
   3. **The elided checks:** `native.elided`.

   The comparison is unchanged: the first set equals the union of the other two, and the other two are disjoint; anything else is U8001 and no executable is written; no flag, environment variable or build mode skips it, `--no-elision` included. If the design record lets a pass remove or hoist a check under a rule of its own (ADR 0106's amendment, RP-4 and OQ-4), each such removal is listed in the build report with its rule and its site, and counts in the comparison as a fourth set, disjoint from the others and never part of `native.elided`; until the design states such a rule, there is none, and the comparison is the three sets above. So the report still lists exactly the checks that are absent.

7. **EL-6, with the release path.**
   - **"Before the C"** reads: an elision removes a check and adds no fact. No pass of the release path receives the proof behind an elision as a premise (an assumed range, a failure path marked impossible) that it could use to remove, move or weaken another check (RP-4, RP-5). A proven fact that the release path uses for speed is used only under RB-7, in a defined form, recorded with its obligation (RP-10).
   - **"Defined forms only"** reads: the remaining operation uses the forms of item 3. `__builtin_assume`, `__builtin_unreachable` and `restrict` read as any construct of the release path whose false premise has no defined meaning: an assumption, an "unreachable" mark, a poison-like value, or a promise that two accesses do not overlap. RP-5 excludes them all.
   - **"No weakened neighbor"** stands as written.
   - **`check-survival`.** Its Una-program triggers stand as written. Its harness builds, for the fixed-width overflow and division kinds, are test builds of the release path itself that keep the check present and feed the failing values directly, showing that the check fires with the shipped release path and its shipped settings; no C harness is involved. The stale-handle trigger is ADR 0106's amendment's (#1307).

8. **§8, gates and tests.**
   - **`elision-record`:** its canary is a test build of the code generator (in the record, "the emitter") that drops one check without recording it, and it must give U8001.
   - **A wrong proof stays defined:** the test build that marks one refuted `overflow` obligation proven builds an executable that computes the wrapped value of item 3, equal to that value as the interpreter's model of the width computes it. The record's "the `sanitize` gate's flags report nothing on it" referred to the sanitizer run over the emitted C, which ADR 0106's amendment withdraws; it reads as the evidence that replaces that run (ADR 0106's amendment, OQ-8, #1307), which MUST report nothing on this executable once it exists.
   - The other gates and tests stand as written.

9. **Alternative C.** "Tell the C compiler the proven facts with `__builtin_assume`" reads as: give the release path's optimizer a proven fact as an assumption whose false premise has no defined meaning. It stays rejected, by RB-7 and RP-5.

10. **Consequences.** "The kernels of ADR 0106 and ADR 0107" are measured in Una, through the release path (#1306); their C versions remain measurement records that `una` never builds.

### Effect

With this amendment, no rule of this record depends on emitted C. It is implementable with the release path, once the design record (#1305) is accepted, and it binds that record: the design states where elision is applied (item 2), how the present checks are read (item 6), and how each check carries its site.

## Amendment (2026-11-25): the range facts of the Cranelift build (EL-1, #1986)

- Status: Accepted by the Owner on 2026-11-29 (proposed 2026-11-25; decision brief item 4, option 1). The accepted text of this record above this amendment is unchanged; where the two differ, this amendment governs. Follow-up cards: #2460, #2461, #2462, #2470.
- Lane: S (it states a trust boundary between the verifier and the code generator)
- Changes no accepted sentence of this record. It states how one existing part of the Cranelift build relates to EL-1, from the code on `main` at commit `540ea4c85` and, for the retag of `Lowerer::unchecked`, at commit `4e15511c1` (#2245), and gives a reading of EL-1 and its follow-ups.

### Context

EL-1 says that `una build` without `--release` (Cranelift, ADR 0055) "keeps every check", and that a Cranelift executable is "the fully checked reference of every release executable". The Context of this record lists, among the executable's checks, "the tag test and promotion path of each `Int` operation (`spec/16 §4` rule 2)".

The Cranelift build already leaves that tag test and promotion path out at some sites, and has since #116 (2026-10-02), before this record. It does so under ADR 0055 NB-3 ("a value whose range a refinement proves MAY use a plain machine integer with no check"), `spec/16 §4` rule 2 and `spec/18 §7`. The code is `crates/una-codegen/src/range.rs` (the range facts) and its two uses in `crates/una-codegen/src/lower.rs` (the lowering of a primitive operation, `Rhs::Prim`, and `Lowerer::prim`). Read literally, EL-1 does not describe this build. This amendment says what the build actually does, and what each fact rests on.

### What range.rs computes

`range.rs` exports three functions:

- `proven_range(ty)` gives the closed interval that values of `ty` lie in, when it is bounded on both sides. It starts from the base type's range (a fixed-width type's least and greatest values; for `Int`, unbounded) and intersects it with the bounds of each refinement of `ty`. `bounds` reads only syntactic forms over `it`: `it in a..b` (with `..<`), `it op c` and `c op it` for `>=`, `>`, `<=`, `<` and `==` with an integer literal `c`, and `and` of those. Any other term (`or`, `!=`, a variable, a call, a literal that does not parse) gives no bound. An empty interval gives `None`.
- `machine_width(ty)` holds when `proven_range(ty)` lies within the tagged range, -2^62 to 2^62 - 1.
- `unrefined(ty)` removes the refinements of an `Int`. Any other type, a fixed-width type with its own refinements included, is returned unchanged.

The code generator applies `unrefined` to the type of every binder whose `Int` refinements it does not count: an unwritten `let`, the components of `let (...)`, the fields bound by a `when` arm, loop state, the item of a `for ... in` loop (`lower.rs:1474`), the state of an `on stop` block (`lower.rs:1209`), a lambda's parameters, the parameters of a handler's operations and the handler's own parameters, and the parameters of a predicate. It keeps the full type for two kinds of binder: a function's parameters, and a `let` whose type the source writes. A lambda's captures keep the type they have in the enclosing scope, so a capture of a function parameter or of a written `let` keeps its `Int` refinement there (F3), proven where that binder is bound.

### The facts, where each comes from, and what it may change

Four kinds of fact feed `machine_width`, directly or beside it:

| Fact | Where it comes from | Kind of trust |
| --- | --- | --- |
| **F1. A small literal.** An integer literal whose value is in the tagged range (`lower.rs`, the `SMALL` test beside `machine_width`) | The literal's digits | Sound by construction: the code generator emits it as the tagged word `(n << 1) \| 1`. Not a fact of `range.rs`. |
| **F2. A fixed-width type's width.** `I8` to `I32` and `U8` to `U32`, at every binder | The `overflow` obligation of each `+`, `-`, `*`, `/`, `mod`, unary `-` and narrowing conversion on a fixed-width type (`spec/18 §3`), the literal check U2022, and the entry points that make fixed-width values | Proven by the verifier at tier 1, which `una build` always runs (`spec/16 §1` rule 5), where an obligation is generated (but see the gap of the `for until` condition below, #2460); a literal is checked by construction. The entry points that make fixed-width values (the runtime's and the host operations') rest on trusted `una-rt` and host code, not on a proof. Inside the body of a `reflect` predicate, which has no `overflow` obligation (`spec/18 §2`), and inside the predicate of `checked`, the code generator sets `exact` and uses no fact at all. |
| **F3. An `Int` refinement that bounds both sides.** At a function's parameter and at a written `let` | A function's parameter: the `precondition`/`refinement` obligation at each call, a call of a function value included (ADR 0037, `spec/12 §3`). A written `let`: its `refinement` obligation | Proven by the verifier at tier 1. |
| **F4. A refinement of a fixed-width type** (`I64` or `U64` bounded inside the tagged range, or any fixed-width type narrowed further), at every binder, since `unrefined` keeps it | The `refinement` obligations at every point where a value flows into the refined position: construction of the record, variant or tuple that holds it, the call of a lambda (ADR 0037), a call's result (the callee's own obligation) | Proven by the verifier at tier 1, under the hypotheses that every obligation carries: the contracts of the standard library (ADR 0033) and of host capabilities (`spec/05 §2`). |

Two parts are trusted local analysis, not proofs:

- **The reading of a refinement** (`bounds`, `intersect`, `proven_range`). The interval it gives contains every value that satisfies the refinement: each recognized form gives its exact bounds, every other form gives none, and a conjunction intersects. This is sound by construction, and covered by the unit test of `range.rs`. A bug there would take a range wider or narrower than the proven one.
- **The choice of which binders keep their refinements** (`unrefined` and its callers in `lib.rs` and `lower.rs`). It is sound only as long as every refinement it keeps is one the verifier proves of every value that reaches the binder. For `Int` it keeps two kinds (F3). For fixed-width types it keeps all (F4), relying on ADR 0037 and on the construction obligations. Note that the code comment at the lambda in `lib.rs` ("a lambda's refinements are not proven of its arguments") is stricter than `spec/12 §3`, which does prove them at each call of a function value. The code is conservative for `Int` and not for fixed-width types. Both are sound under the specification. The difference is stated here so that a later change to either side is reviewed against this amendment.

A fifth premise is a runtime invariant. Every `Int` whose value lies in the tagged range is held tagged: `int_word` in `crates/una-rt/src/values.rs` is the one place that makes an arbitrary-precision object from a computed value, and it makes one only outside the tagged range. Copying between heaps (`import_node`) copies only such objects. This is EL-2a's canonical representation, held by construction in `una-rt`, which is in the trusted base (`spec/16 §4` rule 8). It has no debug assertion or entry-point test yet of the kind EL-2a asks of the release path (#2462).

Update (2026-12-01): #2462 and #1984 (PR #2504) add the debug assertion in `alloc` and `int_value` and the entry-point tests.

The facts change generated code in these ways only:

| Use | Condition | What changes | Kind of change |
| --- | --- | --- | --- |
| `+`, `-`, `*` (`Lowerer::prim`, `Lowerer::unchecked`) | Every operand is F1, or a variable whose type is `machine_width`, and the result's type is `machine_width`, outside `exact` code | The tag test of both operands, the overflow test of the machine operation, and the call of the runtime's promoting operation (`una_rt_int_add`, `_sub`, `_mul`) are left out. The operation is a wrapping 64-bit `iadd`, `isub` or `imul` on the tagged words, and its result has bit 0 forced by one `bor` (since #2245). | **A removed check:** the `Int` promotion path of EL-2, and, for a fixed-width type, the only overflow handling the operation has. No engine tests fixed-width arithmetic at run time: the interpreter computes it exactly, and the obligation proves that it fits. |
| `==`, `!=`, `<`, `<=`, `>`, `>=` | Every operand is F1 or `machine_width`, outside `exact` code (`lower.rs:2930`) | A word comparison (`icmp`) replaces `compare_ints` | **A choice of instruction, on the operand fact.** On two tagged words, both give the same answer. The tag test of the operands is skipped on the operand fact, so under a wrong operand fact the comparison reads a handle's word as a number: a wrong answer, never an access. |
| Representation | None | None. A value stays a tagged word or a handle, as `spec/18 §7` states. `una-cli`'s `arbitrary_precision` only lists in the build report the `Int` parameters and results that are not `machine_width`. | **None.** |

Unary `-`, `div`, `mod`, conversions, and every memory-safety, resource, cancellation and `when` check are not affected by `range.rs`.

Update (2026-12-01): since #2482 (v0.5.4, PR #2511), both engines test the result of each fixed-width `+`, `-`, `*`, `div`, `mod` and unary `-` outside `exact` code against its type's range. Outside it, the run aborts at the operation with U8001 (`una_core::Fault::Overflow`, the same message in both engines) and exit code 3. The unchecked machine operation stays only where any two operands of the type give a result in the tagged range (`+` and `-` up to 32 bits, `*` up to 16 bits), and its result is tested too; `*` on `I32` and `U32` and every operation on `I64` and `U64`, refined or not, take the checked path of `Int`. So, for fixed-width types, the first row of the table above no longer removes the only overflow handling the operation has, and a wrong result fact there costs an abort, not a wrong value. The row stands as written for `Int`.

### What a wrong fact would cost

The removed checks rest on the verifier (encoding, generator, pinned solver, proof cache), on the trusted reading of refinements above, and on the canonical representation. This is the trust that EL-7 states for release elision, here for the Cranelift build, with no `--no-elision` to take it out.

- **A wrong result fact** (operands right, result outside the proven range): the operands are tagged, and the wrapping operation on two tagged words gives an odd word again. The cost is a wrong value, as EL-2 requires.
- **A wrong operand fact** (an operand is in fact a promoted `Int`, a handle): since #2245 (shipped in v0.5.2), `Lowerer::unchecked` forces bit 0 of its result, so the result is always a tagged word, never a handle. The cost is a wrong `Int` value, which EL-2 allows. That value is not arbitrary: it is computed from a handle's word, that is, from a slot number of the heap, which depends on the program's allocation history. It is therefore a covert channel of that history, the same as the release path's remaining operation has under a wrong proof, and within EL-2's bar. A wrong operand fact needs a bug in the verifier, in the trusted reading above or in `una-rt`. It does not arise from a correct proof.

**History: v0.2.0-alpha.3 to v0.5.1.** Before #2245, `Lowerer::unchecked` did not retag its result. A handle in the operation could give an even word, which the rest of the program read as a handle, and could later release. The runtime refuses any word that is not a live handle, and has no `unsafe` code outside `ffi.rs`, so this stayed memory safe (`docs/security/tcb.md` §3.3). But the word could name a live object: a later read returned another value's contents, possibly from a higher label, and a release could free that object early. Because a release build of the runtime reuses a freed slot last in, first out, and a handle has no generation (a debug build quarantines freed slots and reuses them first in, first out: `crates/una-rt/src/values.rs:481-486`), an early free could also make the word name an object allocated later in that slot, such as a closure with captured capabilities: a confusion of authority. This was more than EL-2 allows a wrong proof to cost. It needed a bug in the verifier, in the trusted reading above or in `una-rt`, and never arose from a correct proof. The unretagged path came with #116 (commit `4946a2674`), so every release from v0.2.0-alpha.3 to v0.5.1 has it: v0.2.0-alpha.3, v0.3.0 to v0.3.17, v0.4.0, v0.5.0 and v0.5.1. v0.5.2 and later do not. The release line `release/v0.3` is not patched: its `Lowerer::unchecked` has no retag. Whether to backport #2245 there is a decision for the Owner (#2470).

Update (2026-11-30): #2245 was backported to the branch `release/v0.3` by PR #2475 (merged as `f10e17f46`, closing #2470). Later the same day the Owner decided that no fix is ever backported to an older line (#2483): the v0.3 line is retired, `release/v0.3` is kept as history only and gets no release, so v0.3.18 is never published and every published v0.3.x lacks the retag. Users of those releases upgrade to v0.5.2 or later.

### Finding

The facts that `range.rs` uses to remove a check rest on proven obligations (F2, F3, F4), on literals (F1) and on two trusted local premises (the reading of refinements, the canonical representation), with one exception found by the lane S review of this amendment: **the condition of `for until`**. The verifier read that condition only as a formula, so an operation in it got no `overflow` and no `division` obligation, while the code generator lowers it as code with `exact = false` and the loop state at its fixed-width type. So F2 was taken there with no proof: on `U32` loop state, `x * x` in the condition became the wrapping unchecked multiply, and a verified program printed 4000000000 under `una run` and 4294967295 as a Cranelift executable; with `x / d` and `d: U8` equal to 0, the interpreter stopped with U8001 and the executable used 0. `stop when` was not affected. The fix (the verifier walks the condition as code, with every obligation of code) is #2460, PR #2463, pending at the time of acceptance. Until it is merged, the claim above does not hold of a `for until` condition.

Update (2026-11-30): since #2460 (v0.5.4, PR #2463, merged as `48c603398`), the verifier walks the condition of `for until` as code, with every obligation of code, so the claim above holds of that condition as well.

The bodies of the standard library are not verified (ADR 0033), so a fact used inside them rests on the trusted prelude, as everything inside them does.

The bound on a wrong operand proof, the gap that this amendment first reported, is closed by the retag of #2245 (above).

### Reading of EL-1

1. EL-1's "keeps every check" reads: keeps every check except ADR 0055 NB-3's machine-width arithmetic, where `range.rs` proves the operands and the result in the tagged range from the facts F1 to F4, and except the five unchecked operations listed in item 5. The machine-width part is not an elision of this record. It runs no elision query, adds no entry to `native.elided`, and `--no-elision`, which concerns release builds, does not change it.
2. "The fully checked reference" reads: checked at every site except those. The `elision-equivalence` gate's comparison with the Cranelift build therefore relies on the same proofs at those sites, so it cannot detect a wrong one there. The interpreter, which computes exactly and faults on each operation of item 5, stays the reference.
3. The verifier, the reading of refinements in `range.rs`, the choice of binders in `unrefined`'s callers, the canonical representation of `una-rt`, and the trusted `una-rt` and host entry points that make fixed-width values are in the trusted base of the Cranelift build, for the sites where these facts remove the promotion path (`docs/security/tcb.md` §3.5).
4. A change that widens the facts, such as a new binder that keeps its `Int` refinements, `systems`' `overflow` obligations, or a new kind of check removed, needs an amendment of this record, as a new kind of elision does (EL-2).
5. **Open gap (#2461, lane S).** Five operations of the Cranelift build are unchecked, outside `range.rs`, and rest on their proofs alone. Where the interpreter faults, the executable returns a value. The references are to `main` at commit `15d955b04`:
   - A narrowing conversion (`Prim::Convert`) keeps its value with no test (`crates/una-codegen/src/lower.rs:4192-4202`), on its proven `overflow` obligation. The interpreter faults on a value outside the target (`crates/una-interp/src/machine.rs:4856-4866`).
   - `div` and `mod` on `Int` and on the fixed-width types call `una_rt_int_div` and `una_rt_int_mod` (`lower.rs:4313-4320`), which bind to `values::div` and `values::rem` (`crates/una-rt/src/ffi.rs:320-321`) and give 0 for a zero divisor (`crates/una-rt/src/values.rs:796-812`), on the proven `division` obligation. The interpreter faults (`machine.rs:4799-4807`).
   - `Decimal` divide and remainder by zero give 0 (`crates/una-rt/src/decimal.rs:7-8` and `121-127`), on the proven `division` obligation. The interpreter faults (`machine.rs:5066-5067` and `5118-5126`).
   - A shift of a fixed-width type by an amount outside its width gives 0 (`values::fixed`, `values.rs:3416-3431`), on its proven precondition. The interpreter faults (`machine.rs:4738-4744`).
   - `rescale_exact` on a `Decimal` truncates, so a nonzero digit it drops is lost with no test (`decimal.rs:117-120`), on its proven precondition. The interpreter faults (`machine.rs:5109-5115`).

   This record's Consequences say that division checks "stay in every build", so the zero divisor of `Int`, fixed-width and `Decimal` division is a departure from accepted text, not a reading of it. All five cost a wrong value under a wrong proof, never an access out of bounds, and all five are in the trusted base of the Cranelift build until #2461 adds the checks.

   Update (2026-11-30): since #2461 (v0.5.4, merged as `18364dbf4`), none of the five is unchecked: native code tests the operand and aborts at the operation with U8001, the interpreter's message (shared by both engines, `una_core::Fault`) and exit code 3, and the runtime functions behind them abort instead of returning 0. Reading 1's exception for item 5, reading 2's "except those" for item 5, and their place in reading 3's trusted base no longer apply, and the zero divisor no longer departs from the Consequences. The line references above are to `15d955b04`, before that change.

### Follow-ups

- **Retag the result:** done in #2245 (commit `4e15511c1`, shipped in v0.5.2). `Lowerer::unchecked` forces bit 0 of its result with one `bor`, the form EL-2 gives the release path.
- **The `for until` condition:** #2460 (PR #2463, lane S): the verifier walks the condition as code. Update (2026-11-30): since #2460 (v0.5.4, PR #2463, `48c603398`): done.
- **The five unchecked operations of reading 5** (the narrowing conversion, `div` and `mod` on `Int` and fixed-width types, `Decimal` divide and remainder by zero, fixed-width shifts outside the width, `rescale_exact` dropping a nonzero digit): #2461 (lane S): add the checks to the Cranelift build. Update (2026-11-30): since #2461 (v0.5.4, `18364dbf4`): done.
- **Assert the canonical representation** as EL-2a asks of the release path: #2462, a debug assertion at each runtime entry point and a test, so that the premise above is tested as well as held by construction.

## Amendment (2026-12-01, Proposed): the unsigned remainder on a proven non-negative dividend (#1983)

- Status: Proposed, for the Owner to accept. Implemented with it, in the pull request of #1983, which must not merge before this amendment is accepted. The accepted text of this record and of the amendment of 2026-11-25 above is unchanged; once accepted, this amendment governs where they differ.
- Lane: S (a new use of the range facts of `range.rs` in the Cranelift build, which reading 4 of the amendment of 2026-11-25 says needs an amendment of this record)
- Source: ADR 0106 RB-7 and its measurement (variant 5 of K2, `docs/adr/evidence/0106/result-k2-v5-2026-10-15.json`); EL-2 of this record ("the sign correction of the Euclidean remainder is not a check, and RB-7's unsigned form already removes it where the dividend is proven non-negative"); the performance track, PT-2.5.

### Context

The amendment of 2026-11-25 lists every way the facts of `range.rs` change the code of `una build` without `--release`, and says that `div` and `mod` "are not affected by `range.rs`". Every `mod` calls `una_rt_int_mod`, which computes the truncated remainder and corrects its sign. ADR 0106 measured that the unsigned remainder, on a dividend proven non-negative, gives the whole difference between C and Rust on K2 (0.73x C) in a form that stays defined if the fact were wrong (RB-7). This amendment adds that form to the Cranelift build, and adds one row to the table of uses.

### The rule

A `mod` outside `exact` code whose two operands are each F1 or `machine_width` (the condition of the comparison row), and whose dividend is proven non-negative, is lowered as:

1. the zero-divisor test of #2461, unchanged, first;
2. `x = a >> 1` (arithmetic shift of the dividend's word); the divisor's magnitude `m`: for a literal divisor, the constant `|k|`; otherwise `|b >> 1|`, computed as `(y ^ s) - s` with `s` the sign mask, then forced to at least 1 by `m | (m == 0)`;
3. `r = x urem m`, the unsigned remainder, and the result word `(r << 1) | 1`;
4. for a fixed-width result, the range test of #2482, unchanged.

"Proven non-negative" means: an integer literal at least 0, or a variable whose type's `proven_range` (facts F2 to F4, as `range.rs` reads them) has a least value of 0 or more. A literal divisor 0 keeps the runtime's path, behind the zero-divisor test that always faults there. A negative literal divisor, such as `-7`, is currently lowered as the negation of a literal into an `Int` with no proven range, so it is not a literal operand here and keeps the runtime's path. Every other `mod` keeps the runtime's path.

For a dividend `x >= 0` and a divisor `y != 0`, the Euclidean remainder of `spec/11 §4` lies in `[0, |y|)` and equals the remainder of `x` by `|y|`, which the unsigned remainder computes. So for a correct fact the result is the interpreter's.

### The table of uses, one row added

| Use | Condition | What changes | Kind of change |
| --- | --- | --- | --- |
| `mod` (`Lowerer::prim`, `unsigned_remainder_word`) | Every operand is F1 or `machine_width`, and the dividend is proven non-negative, outside `exact` code | The tag test of both operands, the call of `una_rt_int_mod` and its sign correction are left out; the zero-divisor test and, for a fixed-width result, the range test stay | **A choice of instruction, on the operand facts** (as the comparison row): the sign correction is not a check (EL-2), and a `mod` of two tagged words never promotes, so no promotion path is removed. |

### What a wrong fact would cost

The form is defined at every pair of words (RP-5):

- The divisor's magnitude is at least 1 for every word, so the unsigned remainder never divides by zero and never traps, even on the word 0 or a handle. A tagged zero divisor is stopped before, by the zero-divisor test.
- The remainder is below the magnitude, at most 2^62, so `(r << 1) | 1` is always an odd word in the tagged range: an `Int` immediate, never a word the runtime would read, retain or release as an object. Nothing is retained or released on this path.
- **A wrong sign fact** (a tagged negative dividend) reads the dividend as an unsigned 64-bit number: a wrong remainder in `[0, |y|)`, not the interpreter's. **A wrong operand fact** (a handle) gives a wrong value derived from the handle's word, the covert channel of the heap's history that the amendment of 2026-11-25 already states for the other rows, within EL-2's bar.

The trusted base of these sites is the one reading 3 of the amendment of 2026-11-25 states; `docs/security/tcb.md` §3.5 names `mod` among the uses.

### Evidence

- Unit tests of `crates/una-codegen/src/lower.rs`: the form, folded by Cranelift's own mid-end at opt level `speed`, gives the tagged Euclidean remainder for non-negative dividends and divisors of both signs at the edges of the tagged range, with a variable and with a literal divisor; for every pair of probe words (negative dividends, handles, the word 0, the extreme words) it gives an odd word whose value lies in `[0, m)`; a literal divisor leaves no `urem` and no call after the mid-end; and the selection takes only proven non-negative dividends.
- `tests/conformance/runtime/unsigned_remainder_run`: the outputs at the edges, in both engines through the differential run of `native.rs`, with twins whose dividend may be negative.
- `crates/una-cli/tests/native_faults.rs`: the zero-divisor test stays on this path in both engines, and a wrong sign fact (a stand-in solver that proves everything) costs a wrong value in `[0, |y|)` in the executable, with exit code 0: the values of the unsigned form (`(2^64 - 7) mod 3` is 0), which also shows that the executable takes it at a variable divisor of each sign and at a positive literal one.

### Complexity

O(1) per `mod`: two shifts, four ALU instructions for the magnitude (none for a literal), one unsigned remainder (by a literal, a multiplication by the reciprocal after Cranelift's mid-end), one shift and one `or`. No call, no allocation.
