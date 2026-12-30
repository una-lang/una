# Security advisories

Every security fix of a published Una release that affected an earlier published release, newest first. Each entry says what an accepted program could do, which releases were affected, which release of each line fixed it, and where the fix is described. The source of every entry is the release's section of `CHANGELOG.md` and the specification and design decisions it cites; this page paraphrases them and links them. To report a vulnerability, see `SECURITY.md`.

Fixes are released only in new releases, made from `main`; no fix is backported to an earlier line. Only the latest release is supported, and the lines v0.3.x and v0.1.x are retired and get no more releases (Owner decision of 2026-11-30, ADR 0139, amendment of 2026-11-30, `SECURITY.md`). Users of an affected release, of any line, should upgrade to the latest release, which carries every released fix on this page.

A fix made before any release that it would affect is not an advisory. Neither is hardening that no accepted program reaches. Both are in `CHANGELOG.md`, and the cases this page considered and left out are listed at the end.

## Severity

- **Critical:** an accepted program can move `secret` data, or a decision on it, to a public sink through an ordinary construct.
- **High:** an accepted program breaks a stated guarantee, noninterference or authority, in a narrower shape, or the run uses a handler the checker did not check, or a proof that una accepts is false when the program runs.
- **Medium:** an accepted program reveals `internal`-labeled facts, or one bit decided by them.
- **Low:** details of the machine or account that built a release are exposed in its artifacts, or a crafted package file can make una's output misrender in a terminal, or una's authority review or report under-states what a dependency uses, within the ceiling the root wrote.
- **Availability:** a denial of service: an accepted program that reads untrusted input can be made to use resources, time or memory, without bound or superlinearly in the size of that input.

"Affected" names the releases that `CHANGELOG.md` names. Where it names none, the entry says so, rather than infer a range.

## Advisories

### UNA-SA-086: the trace of a run could show that a task ended without its own answer to a client

- **Severity:** Medium
- **Affected:** v0.4.0 to v0.6.0, in editions `0.4`, `0.5` and `0.6`, in the trace of a program that serves. Run: every release of the range, with editions `0.4` and `0.5`, and v0.6.0 with edition `0.6` too. They were run with `una run`; executables are treated as affected. The macOS builds were run; the Linux builds of the same releases were not, and are treated as affected.
- **Fixed in:** v0.6.1. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.1 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix.
- **Summary:** kind: information flow. When a task ends while it still holds the right to reply, the host answers the client with `500` or `503`. A run with a trace wrote an event for that answer, and whether the task still held the right could depend on `internal` data, while a trace accepts `public` data. The host now answers as before and writes no event. A program needs no edit; build an executable again to give it the fix. Users of an affected release should upgrade.
- **References:** #3595, `spec/31 §1`, ADR 0123, amendment of 2026-12-29.

### UNA-SA-085: a low `--max-depth` could make the output depend on labeled data

- **Severity:** High
- **Affected:** v0.4.0 to v0.6.0, in editions `0.4`, `0.5` and `0.6`, in a run with a `--max-depth` below the chain of calls of a started task. Run: every release of the range, with editions `0.4` and `0.5`, and v0.6.0 with edition `0.6` too. They were run with `una run`; executables are treated as affected. The macOS builds were run; the Linux builds of the same releases were not, and are treated as affected.
- **Fixed in:** v0.6.1. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.1 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix.
- **Summary:** kind: information flow. A run can lower the limit on the depth of calls with `--max-depth`. When the limit was below the chain of calls that leads to a started task and through it, the task could end early, and whether it did could depend on labeled data, `secret` data in the code of a policy included. Only a run that is given such a value is affected. `una run` and executables now refuse such a value before `main` starts, with exit code 2, and name the value that is needed. A much lower value gets a message about `--task-depth` first, and then this one. In a run that lowers the limit, give the value that the last message names, or leave the option out. Build an executable again to give it the check. Users of an affected release should upgrade.
- **References:** #3595, `spec/27 §3`, ADR 0117, amendment of 2026-12-29.

### UNA-SA-084: the work of a policy could decide the order of the output of other tasks

- **Severity:** Critical
- **Affected:** v0.4.0 to v0.6.0, in editions `0.4`, `0.5` and `0.6`, under `una run`, and in native executables under `--virtual-time`. Run: every release of the range, with editions `0.4` and `0.5`, and v0.6.0 with edition `0.6` too. The macOS builds were run; the Linux builds of the same releases were not, and are treated as affected.
- **Fixed in:** v0.6.1. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.1 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix.
- **Summary:** kind: information flow. Tasks take turns. Under `una run` and `--virtual-time`, the work of a policy counted toward the turn of the task that called it, so work on `secret` data could decide where the lines of other tasks came in the output, and how many of them came before a cancellation. UNA-SA-024 covered `secret` data given to a policy as its argument; this covers the data that the policy itself holds. The call of a policy is now one step of the schedule. The order of lines from different tasks can differ from v0.6.0. In these modes, when a run serves no live clients, the turns follow a fixed rule: only what comes from outside the program, such as its inputs, the time that passes and the answers to its requests, can change the order from one run to another. When a program serves live clients, the policy calls of a turn give way after 10 milliseconds, so that other requests are answered. Users of an affected release should upgrade.
- **References:** #3595, UNA-SA-024, `spec/27 §8`, ADR 0117, amendment of 2026-12-29.

### UNA-SA-083: work on a secret between a request and a deadline did not count in the label of the deadline

- **Severity:** High
- **Affected:** v0.4.0 to v0.6.0, in editions `0.4`, `0.5` and `0.6`, at `una check`. The form with a task beside the deadline of a policy is accepted from v0.5.4 only; the others from v0.4.0. Run: every release of the range, with editions `0.4` and `0.5`, and v0.6.0 with edition `0.6` too. The macOS builds were run; the Linux builds of the same releases were not, and are treated as affected.
- **Fixed in:** v0.6.1. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.1 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix.
- **Summary:** kind: information flow. A race or a `tasks` statement can leave a request running. Whether it still runs at a later deadline depends on how long the code between them took, and the outcome of that deadline did not have the label of that code. An outcome labeled `internal` could then depend on `secret` data. A deadline or a race in the code of a policy could also let the policy's result, `public` included, depend on data that the policy does not release: after such a request, beside or around the work of another task or policy on labeled data, or around a function of another module that works on data above the policy's `from`. These programs are now U4001 or U4002. To repair one, do the work on labeled data before the race or after the last deadline, call the policy before the race, or set the time limit in the code that calls the policy. Users of an affected release should upgrade.
- **References:** #3595, `spec/26 §7`, `spec/27 §11`, `spec/07 §5`, ADR 0098 and ADR 0116, amendments of 2026-12-29.

### UNA-SA-082: a library call could lose the labels of its arguments

- **Severity:** Critical
- **Affected:** v0.1.1 to v0.6.0, in every edition, at `una check`. Run: v0.1.1, v0.1.2, v0.1.12, v0.1.13, v0.2.0-alpha.1, v0.3.3, v0.3.7, v0.3.8, v0.3.17, and v0.4.0 to v0.6.0. v0.1.0 refuses the program that was run. Releases of the range that were not run are treated as affected. The macOS builds were run; the Linux builds of the same releases were not, and are treated as affected.
- **Fixed in:** v0.6.1. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.1 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix.
- **Summary:** kind: information flow. A value of a kind that holds a function gives data when the function is called. Where such a value was given to a library function that stores or returns it, such as `append`, `push`, the `with` of a map or the default of `or_else`, the result could have a type that said `public` for data that is `secret`. The same held for `multiply_elements` and `divide_elements` on elements with units, and for `to_hash_map` of entries with a label of their own, both from edition `0.5`. A program could then print the data with no policy. The argument is now compared with its parameter's type, and such a program is U4001. To repair a right program that is now refused, declare both values with the same labels; for an empty literal given directly, bind it first, `const empty = []`, or `let empty = []` in editions `0.1` to `0.4`, and pass the name. Users of an affected release should upgrade.
- **References:** #3595, `spec/14 §1`, `spec/07 §7`, `spec/28 §10`, `spec/29 §17`, ADR 0051 and ADR 0119, amendments of 2026-12-29.

### UNA-SA-081: a native program could end a deep task of a block differently from `una run`

- **Severity:** Medium
- **Affected:** v0.5.6 and v0.5.7, in editions `0.4` and `0.5`, in native executables. Run: the macOS builds of v0.5.6 and v0.5.7, with edition `0.5`; edition `0.4` was not run and is treated as affected, as the Linux builds are. v0.5.5, run too, writes the event of such a task under `una run` and natively alike, as its specification says; upgrade from earlier releases too.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix.
- **Summary:** kind: information flow. A started task that runs too deep ends alone (`spec/27 §7` rule 4). Where the recursion stood in a task of a block that the started task ran, a native program could write an `aborted` event and a line on standard error that `una run` did not write, and whether it did could depend on `internal` data. A native program now ends the started task as `una run` does. Users of an affected release should upgrade.
- **References:** #3528, `spec/27 §7`.

### UNA-SA-080: a secret module constant did not count between two requests of a limited grant

- **Severity:** High
- **Affected:** v0.5.2 to v0.5.7, in edition `0.5`, at `una check`. Run: v0.5.2, v0.5.6 and v0.5.7. v0.5.1 and earlier releases have no module constants. Releases of the range that were not run are treated as affected. The macOS builds were run; the Linux builds of the same releases were not, and are treated as affected.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix.
- **Summary:** kind: information flow. On a grant with limits, how long the code between two requests takes can decide the answer of the second one (`spec/27 §9`). A module constant labeled above `internal` did not count there where its name stood alone, as the bound of a loop. An answer of the grant could then follow the secret. It now counts, and the request is U4001. Users of an affected release should upgrade.
- **References:** #3528, `spec/27 §9`.

### UNA-SA-079: the code of a policy could decide whether and how a client was answered

- **Severity:** High
- **Affected:** v0.4.0 to v0.5.7, in editions `0.4` and `0.5`, in a program that serves. Run: at `una check`, v0.4.0, v0.5.0, v0.5.1, v0.5.2, v0.5.6 and v0.5.7. Releases of the range that were not run are treated as affected. The macOS builds were run; the Linux builds of the same releases were not, and are treated as affected.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix.
- **Summary:** kind: information flow. The body of a policy's `via` function is trusted and not checked by the label rules. A policy could receive the right to reply to a client, or use server operations, so a `secret` could decide what the client received although the policy released nothing of it. A policy now takes no part in answering a peer (U4005). Users of an affected release should upgrade.
- **References:** #3528, `spec/07 §5` rule 10, ADR 0038.

### UNA-SA-078: requests that a policy leaves running did not count in timing labels

- **Severity:** High
- **Affected:** v0.4.0 to v0.5.7, in editions `0.4` and `0.5`, under `una run` and in native executables. Run at `una check`: v0.4.0, v0.5.0, v0.5.1, v0.5.2, v0.5.6 and v0.5.7. Releases of the range that were not run are treated as affected. The macOS builds were run; the Linux builds of the same releases were not, and are treated as affected.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix.
- **Summary:** kind: information flow. A request can still be running when the code after it runs. Where the `via` of a policy made an `Http` request, the labels of what the `via` can hold did not reach the label of requests left running, which deadlines, races, limits and readings of `Clock` carry. Those outcomes could show facts about labeled data. The labels now count (U4001, U4002, U4003). Users of an affected release should upgrade.
- **References:** #3528, `spec/26 §7`, `spec/27 §9`.

### UNA-SA-077: the work of a policy did not count for a deadline that runs beside it

- **Severity:** High
- **Affected:** v0.4.0 to v0.5.7, in editions `0.4` and `0.5`, under `una run` and in native executables.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix.
- **Summary:** kind: information flow. Work that runs beside a deadline can decide whether it passes. Where a policy was called directly in a branch of `together` or `first of`, in a `together for` or in a `tasks` block, what its `via` computes did not count in the label of that work, so the outcome of a deadline beside it could show facts about a `secret`. It now counts (U4001, U4002, U4003). Users of an affected release should upgrade.
- **References:** #3528, `spec/26 §7`, `spec/27 §11`.

### UNA-SA-076: a policy that recurses on a secret in a started task could show it

- **Severity:** Critical
- **Affected:** v0.4.0 to v0.5.7, in editions `0.4` and `0.5`, under `una run` and in native executables.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix.
- **Summary:** kind: information flow. A policy releases only what it returns (`spec/07 §5`). In a started task, a policy whose `via` called itself to a depth made of `secret` data could end the task, so a line of output or the answer of a server showed facts about the secret. The call of such a policy is now U4002. Users of an affected release should upgrade.
- **References:** #3528, `spec/07 §5`, `spec/27 §11`.

### UNA-SA-075: the trace of a deep started task could show labeled data

- **Severity:** Medium
- **Affected:** v0.4.0 to v0.5.7, in editions `0.4` and `0.5`, in the trace of a run. Run: v0.4.0 and v0.5.0 to v0.5.7, in both engines. The macOS builds were run; the Linux builds of the same releases were not, and are treated as affected.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix.
- **Summary:** kind: information flow, in the trace only. Whether an operation of a started task appears in the trace could follow how deep the task had gone, which labeled data can decide. A started task whose call depth can depend on data above `public` now writes no events to the trace, and `una report` lists it in `information.untraced`. Users of an affected release should upgrade.
- **References:** #3528, `spec/27 §7`, ADR 0117.

### UNA-SA-074: in a started task, the depth of a recursion could show labeled data

- **Severity:** High
- **Affected:** v0.4.0 to v0.5.7, in editions `0.4` and `0.5`, at `una check`, under `una run` and in native executables. Run: at `una check`, v0.4.0, v0.5.0, v0.5.1, v0.5.2, v0.5.6 and v0.5.7. The editions before `0.4` have no tasks. With edition `0.5`, v0.5.0 and v0.5.1 do not accept all of the program and are treated as affected. Releases of the range that were not run are treated as affected. The macOS builds were run; the Linux builds of the same releases were not, and are treated as affected.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix.
- **Summary:** kind: information flow. A started task that runs past `--task-depth` ends alone, and what it would do next does not happen (`spec/27 §7` rule 4). The checker did not count every call that raises this depth: a call in an argument, in a function given to a call, in a generic function, through a generic function used as a value, or in the block of a `tasks` statement. So an effect that followed could depend on labeled data. These calls are now counted, and such an effect is U4002. Users of an affected release should upgrade.
- **References:** #3528, `spec/27 §7`, `spec/27 §8`, ADR 0117.

### UNA-SA-073: a `skip` inside the value of an assignment left the assigned place without the label of its condition

- **Severity:** Critical
- **Affected:** v0.4.0 to v0.5.7, in editions `0.4` and `0.5`, under `una run` and in native executables, on every platform. Edition `0.3` and earlier have no `skip`.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix: apply the step at the end of the summary there.
- **Summary:** kind: information flow. In a loop, `y = if p` can take its value from a block that holds a `skip` under a condition. The `skip` leaves `y` as it was, so whether `y` changes depends on that condition. The checker did not give `y` its label, so a `public` result could show the value of a secret: a function that takes a `secret Bool` and returns `Int` was accepted and returned one number for `true` and another for `false`. The place now needs the label of the condition (U4001), as in an assignment that follows the `skip`. Users of an affected release should upgrade; until then, write a `skip` as a statement of the loop's body, before the assignment and not inside its value: there the checker applies the label. Where the `skip` stood inside `if p`, its new condition needs `p` as well. So `y = if p` with `if i == k` and `skip` in its block, then `i`, and `else 0 - i`, becomes `if p and i == k` with `skip` in its block, and after it `y = if p then i else 0 - i`. For a `skip` in the `else` part, the condition is `not p and ...`.
- **References:** #3528, `spec/26 §3`, ADR 0116.

### UNA-SA-072: an operation listed twice with two conditions was compared by one of them

- **Severity:** High
- **Affected:** v0.3.10 to v0.5.7 in edition `0.3`, and v0.4.0 to v0.5.7 in editions `0.4` and `0.5`, under `una run` and in native executables, on every platform. Locks are affected from v0.3.11 in `una.toml` and from v0.4.0 in `ita.una`, and path dependencies from v0.4.0. Editions `0.1` and `0.2` have no `where` on an operation.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release, the retired v0.3.x line included. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix: apply the step at the end of the summary there.
- **Summary:** kind: authority. A `uses` clause gives an operation a condition with `where`. Where one clause listed the same operation twice, as in `print where n > 10, print where n > 0`, the body could run it under either condition, while a caller and a lock were compared with the first one only. So a function could perform the operation where its caller's header, or the project's lock, does not allow it: a caller limited to one file could read another one that the run grants. The same held for a function that `contracts` of `ita.una` names twice. An operation now has at most one condition in a clause (U1002), and one in a lock (U7002 in `una.toml`, U7008 in `ita.una`). Users of an affected release should upgrade; until then, list each operation once in every `uses` clause and lock, with its conditions joined by `and`, and name each function once in `contracts`. `una obligations` lists the condition that each operation was proven with, to compare with the header and the lock; `una report` shows only the first condition of an operation listed twice.
- **References:** #3528, `spec/05 §9`.

### UNA-SA-071: two generic functions with type parameters of one name could lose a timing label

- **Severity:** High
- **Affected:** v0.4.0 to v0.5.7, in editions `0.4` and `0.5`, at `una check`. Run: v0.4.0, v0.5.0, v0.5.1, v0.5.2, v0.5.6 and v0.5.7. With edition `0.5`, v0.5.0 and v0.5.1 do not accept all of the program and are treated as affected. Releases of the range that were not run are treated as affected. The macOS builds were run; the Linux builds of the same releases were not, and are treated as affected.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix.
- **Summary:** kind: information flow. The timing label of work that runs beside a deadline took the labels of a type parameter by its name. Where two generic functions named a parameter alike, the timing that followed `secret` data could reach `public` output, across packages too. The label now keeps each function's own type parameter (U4001, U4002). Users of an affected release should upgrade.
- **References:** #3528, `spec/27 §11`, `spec/26 §7`.

### UNA-SA-070: the size of a hash set of secret values had no label

- **Severity:** Critical
- **Affected:** v0.5.0 to v0.5.7, in edition `0.5`, at `una check`. Run: v0.5.0, v0.5.1, v0.5.2, v0.5.6 and v0.5.7. The program uses `std.collections`, which exists from edition `0.5`; no program was run for edition `0.4`. Releases of the range that were not run are treated as affected. The macOS builds were run; the Linux builds of the same releases were not, and are treated as affected.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix.
- **Summary:** kind: information flow. In a generic function, the size and the other reads of a `HashSet` or a `HashMap` of values of a type parameter did not carry the labels of the type argument, although they can depend on the values. A `secret` could reach `public` output. These reads now carry the label (U4001, U4002 or U4003 where it is used below). Users of an affected release should upgrade.
- **References:** #3528, `spec/07 §7`, ADR 0119.

### UNA-SA-069: the label of a deadline or a race was lost in the result of a function

- **Severity:** Critical
- **Affected:** v0.2.0-alpha.3 to v0.5.7, in editions `0.2` to `0.5`, each from the first release that serves it, at `una check`. Run: v0.3.3, v0.3.9, v0.3.14, v0.3.15, v0.3.17, v0.4.0, v0.5.0, v0.5.1, v0.5.2, v0.5.6 and v0.5.7. v0.2.0-alpha.3 and v0.3.0 to v0.3.2 have no macOS build, were not run and are treated as affected; v0.2.0-alpha.2 does not accept the programs. With edition `0.5`, v0.5.0 and v0.5.1 do not accept all of the program and are treated as affected. Releases of the range that were not run are treated as affected. The macOS builds were run; the Linux builds of the same releases were not, and are treated as affected.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix.
- **Summary:** kind: information flow. The result of a generic function, or of a private function whose `uses` is inferred, could miss the timing label of a `within` or a `first of` in its body or in the functions it calls. The outcome of a deadline on `secret` data could then reach `public` output. The labels are now settled after every header and timing label is known (U4001). Users of an affected release should upgrade.
- **References:** #3528, `spec/07 §7`, `spec/27 §5`.

### UNA-SA-068: a returned function could carry `secret` data to a `public` place

- **Severity:** Critical
- **Affected:** v0.2.0-alpha.3 to v0.5.7, in editions `0.2` to `0.5`, each from the first release that serves it, at `una check`. Run: v0.3.3, v0.3.9, v0.3.14, v0.3.15, v0.3.17, v0.4.0, v0.5.0, v0.5.1, v0.5.2, v0.5.6 and v0.5.7. v0.2.0-alpha.3 and v0.3.0 to v0.3.2 have no macOS build, were not run and are treated as affected; v0.2.0-alpha.2 does not accept the programs. With edition `0.5`, v0.5.0 and v0.5.1 do not accept all of the program and are treated as affected. Releases of the range that were not run are treated as affected. The macOS builds were run; the Linux builds of the same releases were not, and are treated as affected.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix.
- **Summary:** kind: information flow. In the value that a generic function returns, a function inside a list or a constructor lost the labels of the type parameters, and the labels that a returned function gives to its own parameters were not compared at the return. An accepted program could show a `secret` value as `public`. Both are now U4001. Users of an affected release should upgrade.
- **References:** #3528, `spec/07 §7`, ADR 0067.

### UNA-SA-067: the `requires` clauses of `main` were assumed and never proven

- **Severity:** High
- **Affected:** v0.1.0 to v0.5.7, in every edition that the release serves, at `una check`. Run: v0.1.0, v0.1.13, v0.2.0-alpha.2, v0.3.3, v0.3.9, v0.3.14, v0.3.15, v0.3.17, v0.4.0, v0.5.0, v0.5.1, v0.5.2, v0.5.6 and v0.5.7. With edition `0.5`, v0.5.0 and v0.5.1 do not accept all of the program and are treated as affected. Releases of the range that were not run are treated as affected. The macOS builds were run; the Linux builds of the same releases were not, and are treated as affected.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix.
- **Summary:** kind: soundness. The host calls `main`, so no call in the program proves its `requires` clauses. The verifier used them as facts, and a contract could rest on a clause that is false. Each `requires` of the `main` that a run starts is now an obligation at the clause (U5001, or U5002 where the solver cannot decide it). Users of an affected release should upgrade.
- **References:** #3528, `spec/04 §8`, `spec/12 §3`.

### UNA-SA-066: the handling clauses of an in-place update were dropped

- **Severity:** Critical
- **Affected:** v0.2.0-alpha.3 to v0.5.7, in editions `0.2` to `0.5`, each from the first release that serves it, at `una check`. Run: v0.3.3, v0.3.9, v0.3.14, v0.3.15, v0.3.17, v0.4.0, v0.5.0, v0.5.1, v0.5.2, v0.5.6 and v0.5.7. v0.2.0-alpha.3 and v0.3.0 to v0.3.2 have no macOS build, were not run and are treated as affected; v0.2.0-alpha.2 does not accept the programs. With edition `0.5`, v0.5.0 and v0.5.1 do not accept all of the program and are treated as affected. Releases of the range that were not run are treated as affected. The macOS builds were run; the Linux builds of the same releases were not, and are treated as affected.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix.
- **Summary:** kind: soundness and information flow. `if none use`, a deadline and `with` on an in-place update, such as a `pop` from a stack, did not apply as on a call. The program could continue with a value other than the one written. In a native executable it could print another value that the program held, a `secret` one included, or stop abnormally. The clauses now apply as those of a call, and what they give is proven (U5001). Users of an affected release should upgrade.
- **References:** #3528, `spec/06 §3`, `spec/09 §3`, `spec/27 §5`.

### UNA-SA-065: a block that ends in a statement could stand for any result type

- **Severity:** High
- **Affected:** v0.2.0-alpha.3 to v0.5.7, in editions `0.2` to `0.5`, each from the first release that serves it, at `una check`. Run: v0.3.3, v0.3.9, v0.3.14, v0.3.15, v0.3.17, v0.4.0, v0.5.0, v0.5.1, v0.5.2, v0.5.6 and v0.5.7. v0.2.0-alpha.3 and v0.3.0 to v0.3.2 have no macOS build, were not run and are treated as affected; v0.2.0-alpha.2 does not accept the programs. With edition `0.5`, v0.5.0 and v0.5.1 do not accept all of the program and are treated as affected. Releases of the range that were not run are treated as affected. The macOS builds were run; the Linux builds of the same releases were not, and are treated as affected.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix.
- **Summary:** kind: soundness. A block whose last line is a statement, such as an assignment or a `for`, has `unit` as its value. That value was not compared with the expected type, so a function could be declared to return another type. A native program could then stop abnormally, or a proof could be false. It is now U2001 at the statement. Users of an affected release should upgrade.
- **References:** #3528, `spec/17 §1`, `spec/26 §3`.

### UNA-SA-064: a call with an `edit` argument did not prove all of its result

- **Severity:** High
- **Affected:** v0.2.0-alpha.3 to v0.5.7, in editions `0.2` to `0.5`, each from the first release that serves it, at `una check`. Run: v0.3.3, v0.3.9, v0.3.14, v0.3.15, v0.3.17, v0.4.0, v0.5.0, v0.5.1, v0.5.2, v0.5.6 and v0.5.7. v0.2.0-alpha.3 and v0.3.0 to v0.3.2 have no macOS build, were not run and are treated as affected; v0.2.0-alpha.2 does not accept the programs. Releases of the range that were not run are treated as affected. The macOS builds were run; the Linux builds of the same releases were not, and are treated as affected.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix.
- **Summary:** kind: soundness. The result of a function with an `edit` parameter was not proven at every position of its declared type, and the default of `if error use` or `if none use` after such a call was taken to satisfy the refinement of the result. A contract listed as proven could be false when the program ran. Both are now proven as for any other call (U5001). Users of an affected release should upgrade.
- **References:** #3528, `spec/06 §3`, `spec/12 §3`, `spec/17 §4`.

### UNA-SA-063: the fields of an `Entry` did not keep their refinements

- **Severity:** High
- **Affected:** v0.3.15 to v0.5.7, in editions `0.3` to `0.5`, each from the first release that serves it, at `una check`. Run: v0.3.15, v0.3.16, v0.3.17, v0.4.0, v0.5.0, v0.5.1, v0.5.2, v0.5.6 and v0.5.7. v0.3.9 to v0.3.14 do not accept the constructs that are accepted wrongly here. Releases of the range that were not run are treated as affected. The macOS builds were run; the Linux builds of the same releases were not, and are treated as affected.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix.
- **Summary:** kind: soundness. An `Entry` could be built with a key or a value that broke the refinement of its type, and a field read from an `Entry` could lose the refinement of its own type. A contract listed as proven could be false when the program ran. The arguments of `Entry(...)` are now proven, and a field read keeps its refinements (U5001). Users of an affected release should upgrade.
- **References:** #3528, `spec/12 §3`, ADR 0103.

### UNA-SA-062: a value was not proven at every position of the type that it entered

- **Severity:** High
- **Affected:** v0.1.0 to v0.5.7, under `una run`, and in native executables from v0.3.3. Not every form exists in each edition.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix.
- **Summary:** kind: soundness. A value has to meet the refinements of the type that takes it, inside lists, function types and other nested types too (`spec/12 §3`). Some positions were not compared, so a contract listed as proven could be false when the program ran. One rule now compares every position, and function types inside an invariant type argument are compared both ways (U5001). Users of an affected release should upgrade.
- **References:** #3528, `spec/12 §3`, ADR 0037, ADR 0046, ADR 0103.

### UNA-SA-061: a measured number of a fixed-width type could wrap inside a clause

- **Severity:** Critical
- **Affected:** v0.3.15 to v0.5.7, in editions `0.3` to `0.5`, each from the first release that serves it, at `una check`. Run: v0.3.15, v0.3.16, v0.3.17, v0.4.0, v0.5.0, v0.5.1, v0.5.2, v0.5.6 and v0.5.7. Earlier releases that were run do not accept the units that the programs use. Releases of the range that were not run are treated as affected. The macOS builds were run; the Linux builds of the same releases were not, and are treated as affected.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix.
- **Summary:** kind: soundness and information flow. In a clause, numbers are read as `Int` (`spec/18 §2`). A literal in a unit, and the result of unary `-` and of `convert()`, kept their fixed-width type. A contract could then be proven with a wrapped number, and the bound of a policy could be passed. Each is now an `Int` of the unit, and a fixed-width place no longer takes it (U2001). Users of an affected release should upgrade.
- **References:** #3528, `spec/18 §2`, `spec/25 §6`.

### UNA-SA-060: a refinement of a field was used where the field had no value

- **Severity:** Critical
- **Affected:** v0.1.0 to v0.5.7, in editions `0.1` to `0.5`, each from the first release that serves it, at `una check`. Run: v0.1.0, v0.1.13, v0.2.0-alpha.2, v0.3.3, v0.3.9, v0.3.14, v0.3.15, v0.3.17, v0.4.0, v0.5.0, v0.5.1, v0.5.2, v0.5.6 and v0.5.7. Releases of the range that were not run are treated as affected. The macOS builds were run; the Linux builds of the same releases were not, and are treated as affected.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix.
- **Summary:** kind: soundness and information flow. The verifier used what a kind says of its fields also on paths that have no value of the kind, such as the `None` arm of a `when`. A contract could be listed as proven and be false when the program ran, and the bound of a policy could be passed. The refinement now holds only where the field has a value, and an obligation that rested on it elsewhere is refused (U5001, or U5002 where the solver finds no answer). Users of an affected release should upgrade.
- **References:** #3528, `spec/12 §3`, ADR 0033.

### UNA-SA-059: a dependency's own `checked` budget was not applied, and the report showed the root's

- **Severity:** Low
- **Affected:** v0.4.0 to v0.5.7, in editions `0.4` and `0.5`, at `una check` and in `una report`, for packages with dependencies. Earlier editions have no dependencies.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix: apply the step at the end of the summary there.
- **Summary:** kind: a budget that was not applied. `checked` replaces a proof with a test at run time, and a package states in the `escapes` section of its `ita.una` how many times each module may use it, 0 without that section (`spec/06 §6`). The modules of a dependency were held to the root's budget only. So a dependency that declares no budget could use `checked` within the root's, and `una report` listed the use with the root's budget beside it. Every `checked` still ran its test, every use was listed with its right count, and the root's budget always held. A dependency's module is now held to the smaller of its own budget and the root's (`spec/30 §12`), U7003 at its file, and the report shows that budget. Users of an affected release should upgrade; until then, run `una ita lock` and `una check` in a copy of the dependency's own directory, where its own budget applies.
- **References:** #3212, `spec/06 §6`, `spec/13 §6`, `spec/30 §12`.

### UNA-SA-058: a `systems` dependency of an `app` package was checked as `app`, without its `overflow` obligations

- **Severity:** Medium
- **Affected:** v0.4.0 to v0.5.7, in editions `0.4` and `0.5`, at `una check`, for a dependency whose `ita.una` says `profile systems` under a root whose profile is `app`. Earlier editions have no dependencies.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix: apply the step at the end of the summary there.
- **Summary:** kind: soundness. In a `systems` package no result of `Int` arithmetic promotes to a big integer, and the verifier proves it (`spec/18 §3` rule 5). Each package is checked under its own profile, but a `systems` dependency was checked under the profile of its root. Under an `app` root its `Int` operations had no `overflow` obligation, so `n * n` on an unbounded `Int` was accepted there and its result promoted. In the programs that were run, `una run` and the native executable printed the exact result, and no label or authority guarantee was broken. A dependency is now checked under the profile that its own `ita.una` declares, and such an operation is U5001 at the dependency's file. Users of an affected release should upgrade; until then, run `una ita lock` and `una check` in a copy of each `systems` dependency's own directory, where its own profile applies.
- **References:** #2891, `spec/18 §3`, `spec/30 §12`, ADR 0109, ADR 0122.

### UNA-SA-057: a policy's `via` function could differ from the policy in a nested refinement, so tier 1 used a false fact as proven

- **Severity:** High
- **Affected:** v0.3.15 to v0.5.7 in edition `0.3`, and v0.4.0 to v0.5.7 in editions `0.4` and `0.5`, at `una check`, under `una run` and in native executables. Earlier releases, and editions `0.1` and `0.2`, refuse a refined type argument (U2002).
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix: apply the step at the end of the summary there.
- **Summary:** kind: soundness. The types of a policy's `via` function match the policy's `from` and `to` except for labels, refinements included (`spec/07 §5` rule 4). The checker compared the refinements at the top of the types only. So a refinement inside a type, as the element of a list or the value of an `Option`, could differ: a policy `to public List[Pos]` could name a function that returns `List[Int]`, and a policy `from internal List[Int]` could name one that takes `List[Pos]`. The verifier then used the refinement as a fact. A division by such an element was accepted as proven, and the run stopped with U8001, division by zero; the executables of v0.3.15 to v0.5.3 went on with a quotient of 0. Only a trusted module can declare a policy, and no label was lowered beyond what the policy states. The refinements are now compared at every position, and a difference is U4005 at `via`. Users of an affected release should upgrade; until then, write in the type of each `via` function the same refinements as in the policy's `from` and `to`: an affected release then refuses a body that does not prove them (U5001).
- **References:** #2889, `spec/07 §5`, `spec/07 §7`, ADR 0047, #2461.

### UNA-SA-056: a `together for` could be given a type that its list does not have

- **Severity:** Critical
- **Affected:** v0.3.0 to v0.5.7 in edition `0.2`, v0.3.9 to v0.5.7 in edition `0.3`, and v0.4.0 to v0.5.7 in editions `0.4` and `0.5`, at `una check`, under `una run` and in native executables. Earlier releases, and edition `0.1`, have no `together`.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix: apply the step at the end of the summary there.
- **Summary:** kind: soundness and information flow. A `together for` makes a list, and the list has to meet the type that its position expects (`spec/19 §2` rule 2). The checker did not compare the two where the `together for` was the last line of a function, a branch, or the value of an annotated binding or an assignment. So a function declared `-> Unit` whose last line was a `together for` was accepted and its list was dropped, and with `attempt` in the body the failures in the list were dropped too: a program could report that all was saved after a save had failed. A function declared to return an `Int` or a record could return the list in its place, and the labels of the elements were lost: a `secret` number was printed as `public`, under `una run` where an `Int` was declared and in a native executable where a record was. In native executables, a function that `una check` had proven to give a result above 0 gave -5, and a program that called such a list as a function was stopped with signal 11, at a call of address 0. The list is now compared with the expected type, and a program where they differ is refused (U2001). Users of an affected release should upgrade; until then, bind the list to a name with no type annotation, as `const ys = together for x in xs`, and use that name: an affected release then refuses the program where it should (U2001).
- **References:** #2966, `spec/19 §2`, `spec/10 §8`.

### UNA-SA-055: `uses` accepted a type parameter in the place of a capability, so a function could use more than its header says

- **Severity:** High
- **Affected:** v0.1.0 to v0.5.7, at `una check` and under `una run`, and in native executables from v0.2.0-alpha.3, the first release that builds these programs. In edition `0.1` from v0.1.0, in edition `0.2` from v0.2.0-alpha.2, in edition `0.3` from v0.3.9, and in editions `0.4` and `0.5` from v0.4.0. v0.1.11 was not run and is treated as affected, as the releases before and after it are. The macOS builds were run; the Linux builds of the same releases were not, and are treated as affected.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix: apply the step at the end of the summary there.
- **Summary:** kind: authority. `uses @x: C` names a capability (`spec/05 §2`). The checker accepted a type parameter there, in a function's header and in a function type, and then did not check what the code used under that name. So a public function that declares `uses @shop: Shop[look]` could reach `buy` through a private generic function, while a direct call of the same operation was refused (U3002). `una report` listed the smaller authority, and a dependency could go past the ceiling that its root writes for it. The grants of a run still held in the programs that were run. It is now U3001 at the name. Users of an affected release should upgrade; until then, look for a `uses` clause that names a type parameter, in the package and in its dependencies, and name the capability there.
- **References:** #3528, `spec/05 §2`, `spec/05 §4`.

### UNA-SA-054: `fails` accepted a type parameter in the place of a sum kind, so a failure could be read as another kind

- **Severity:** Critical
- **Affected:** v0.1.0 to v0.5.7. In edition `0.1` from v0.1.0, in edition `0.2` from v0.2.0-alpha.2, in edition `0.3` from v0.3.9, and in editions `0.4` and `0.5` from v0.4.0: `una check` accepts the program. In native executables, from v0.2.0-alpha.3, the first release that builds these programs, the wrong value comes out. Under `una run` the same programs stop with an internal error, in every release run. v0.1.11 was not run and is treated as affected, as the releases before and after it are. The macOS builds were run; the Linux builds of the same releases were not, and are treated as affected.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix: apply the step at the end of the summary there.
- **Summary:** kind: soundness and information flow. `fails E` names a sum kind (`spec/04 §2`). The checker accepted a type parameter there and then gave the failure no type, so a caller could bind it, after `attempt`, to a kind that it is not. A native program then read the fields of one kind as those of the other: a function that `una check` had proven to give a result above 0 gave -5, and a `secret` field came out as `public` and was printed. In the same programs the interpreter stopped with an internal error. With the kind named, both are refused (U2001). A type parameter after `fails` is now U2002 at the name. Users of an affected release should upgrade; until then, name the kind in every `fails` clause.
- **References:** #3528, `spec/04 §2`.

### UNA-SA-053: `una run` could read another value where a loop installs a capability with the name of a value

- **Severity:** Critical
- **Affected:** under `una run` and `una test` only; programs built with `una build` were right. v0.3.0 to v0.5.7 in edition `0.2`, v0.3.9 to v0.5.7 in edition `0.3`, and v0.4.0 to v0.5.7 in editions `0.4` and `0.5`. Edition `0.1` has no `for`, so the program cannot be written there. The macOS builds were run; the Linux builds of the same releases were not, and are treated as affected.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix: apply the step at the end of the summary there.
- **Summary:** kind: soundness and information flow. A value and a capability can have one name (`spec/11 §2`). Where a `with` in a loop, or in a task of a `together`, bound a capability of a value's name, the interpreter gave the value up too early, and a later turn or task read another value or stopped with the internal error U8001. A value that a contract had proven could be wrong, an operation could run although its `where` condition excluded it, and a branch on `secret` data could decide a `public` output. The value now stays. Users of an affected release should upgrade; until then, give values and capabilities different names, or run the program built with `una build`.
- **References:** #3528, `spec/11 §2`.

### UNA-SA-052: `una run` could lose a text that only an `on stop` block still reads

- **Severity:** Critical
- **Affected:** under `una run` and `una test` only; programs built with `una build` were right. v0.4.0 to v0.5.7, in editions `0.4` and `0.5`. Earlier releases have no `for ever` with `on stop`.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix: apply the step at the end of the summary there.
- **Summary:** kind: soundness and information flow. When the body of a `for ever` appended to a binding that started as another text, the `on stop` block could read that other text as `unit` in the interpreter, and its length ended the run with the internal error U8001. A server was affected in the same way: when the host stopped it, its `on stop` block read `unit`. Whether the text was lost could depend on a branch on `secret` data, so a `public` line that the block printed could follow a secret, and a fact that a contract had proven could be false there. The block now sees the text. Users of an affected release should upgrade; until then, run the program built with `una build`.
- **References:** #3528, `spec/26 §5`, ADR 0116.

### UNA-SA-051: a policy could name in `via` a function with an `edit` or `take` parameter

- **Severity:** Critical
- **Affected:** v0.2.0-alpha.3 to v0.5.7 in edition `0.2`, v0.3.9 to v0.5.7 in edition `0.3`, and v0.4.0 to v0.5.7 in editions `0.4` and `0.5`, under `una run`, and in native executables from v0.3.0, the first release that builds such a program. Edition `0.1` has no `edit`. The macOS builds were run; the Linux builds of the same releases were not, and are treated as affected.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix: apply the step at the end of the summary there.
- **Summary:** kind: information flow. A policy call gives its caller the result of its `via` function (`spec/07 §5` rule 4). A function with an `edit` parameter also gives back the parameter's new value, and the engines released that value beside the result: a policy that should release only the number 7 printed a `secret` number beside it. From v0.3.0, the interpreter did so in the three programs that were run, native code in two of them; in the third, native code printed a wrong number that was not the secret. In v0.2.0-alpha.3, `una run` stopped with an internal error when such a program printed the released value, but a comparison of two released values showed whether the secrets were equal. Such a function is now U2021 at the name after `via`. A `take` parameter is refused by the same rule. Users of an affected release should upgrade; until then, declare a plain parameter in every function that a policy names.
- **References:** #3528, `spec/07 §5`, `spec/17 §3`.

### UNA-SA-050: a nested call into a boundary module or a dependency skipped the ceiling of the outer one

- **Severity:** High
- **Affected:** v0.3.13 to v0.5.7 in edition `0.3`, and v0.4.0 to v0.5.7 in editions `0.4` and `0.5`, under `una run` and in native executables. v0.3.11 and v0.3.12 read the `[boundaries]` table and check no call at all. Earlier releases, and editions `0.1` and `0.2`, have no such table.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix: apply the step at the end of the summary there.
- **Summary:** kind: authority and information flow. A module under `boundaries`, or a dependency, uses only what its `may` lines allow, through the functions that it is given too (`spec/05 §4`), and does not release labeled data (U3024). For code written inside several such calls, the checker asked this of the innermost call only. So `outer_of(n, f: fn(m) -> inner_of(m, f: fn(k) -> say(k)))` let the outer module run `say` with no `may` line for it, and in the same shape code inside a boundary reached a policy that released a secret. The same calls without the nesting were refused. Each enclosing call is now asked (U3021, U3024). Users of an affected release should upgrade; until then, put each inner call into a function of its own and give that function by its name, as `outer_of(n, f: inner_say)`: an affected release then refuses the program where it should (U3021, U3024).
- **References:** #3528, `spec/05 §4`, `spec/07 §6`, `spec/30 §3`, ADR 0093.

### UNA-SA-049: a function given to a built-in left events in the trace that labeled data decided

- **Severity:** Critical
- **Affected:** v0.4.0 to v0.5.7, in the trace of `una run --trace` and of `--trace` of an executable, in editions `0.1` to `0.5`: by a function that installs its own handler in edition `0.1`, and by any function with operations from edition `0.2`. In v0.1.0 to v0.3.17 the trace shows such events too, which was the specified behavior of those releases; it is not safe there.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix: apply the step at the end of the summary there.
- **Summary:** kind: information flow, in the trace only. Code that runs under a label above `public` leaves no events in a trace (`spec/26 §6` rule 4). A function given by name to `map`, `filter`, `fold`, `first_where`, the `update` of a map or a method of a dense value did, so a trace could have one event for each element of a `secret` list. So did a lambda given to `first_where` whose result is `secret`: the number of events showed where the search stopped. Standard output was the same. Such calls are now quiet in every form in which the function is given. Users of an affected release should upgrade; until then, treat every trace as data with the highest label of the program's inputs.
- **References:** #3528, `spec/07 §7`, `spec/19 §3`, `spec/26 §6`.

### UNA-SA-048: a function given before the labeled list that decides its calls was checked as if public data decided them

- **Severity:** Critical
- **Affected:** v0.2.0-alpha.3 to v0.5.7 in edition `0.2`, v0.3.9 to v0.5.7 in edition `0.3`, and v0.4.0 to v0.5.7 in editions `0.4` and `0.5`, at `una check`, under `una run` and in native executables. The form with `first_where` in a function that passes its own parameter starts at v0.3.0. In edition `0.1` a function with effects cannot be given to these built-ins. The macOS builds were run; the Linux builds of the same releases were not, and are treated as affected.
- **Fixed in:** v0.6.0. Upgrade to it from any earlier release, the retired v0.1.x and v0.3.x lines included. v0.6.0 is a macOS arm64 release. On Linux, and on Windows through WSL 2, v0.5.6 is the latest release and does not have the fix: apply the step at the end of the summary there.
- **Summary:** kind: information flow. A function that `map`, `filter`, `fold` or `first_where` runs is checked under the label of what decides its calls (`spec/07 §7`). The checker took that label from the arguments written before the function only. So `map(ys, each: say)` over a `secret` list was refused with U4002, and `map(each: say, xs: ys)` was accepted and printed one line for each element, which shows the length of the list. In two more forms the order did not matter. A lambda that was only a part of the argument, as the receiver of a call in the condition of an `if`, was not checked as anywhere else. And a function that passes its own parameter to `first_where` could be given a predicate with a `secret` result that has effects or can fail, so the point at which the search stopped showed that result. Every argument now counts, in any order, and both forms are refused (U3003, U4002). Users of an affected release should upgrade. Until then, do all three: write the list before the function; give the function itself, by its name or as a lambda, and no larger expression that contains it; and write a `for` loop in the place of a `first_where` whose predicate has effects or can fail.
- **References:** #3528, `spec/07 §3`, `spec/07 §7`.

### UNA-SA-047: a call through a function value with `uses` or unhandled `fails` in the body of an opaque predicate was accepted

- **Severity:** Medium
- **Affected:** at tier 1 (`una check`). Run on the release binaries with the conformance cases of the fix:
  - **A call of a function value whose type has `uses`,** every published release from v0.1.0 through v0.5.6: accepted by v0.1.0 in edition `0.1`, by v0.3.13 in edition `0.1`, and by v0.5.6 in editions `0.1` and `0.5`, while v0.1.0 and v0.3.13 refused a named call of a function with `uses` there (U2015). The releases and editions between those run are inferred from them.
  - **A call of a function value with unhandled `fails`, and a call of a function whose `uses of` or `fails of` argument performs operations or can fail:** accepted by v0.5.6 in edition `0.5`. Only v0.5.6 was run for these cases; earlier releases were not run, and this entry infers no range for them.
- **Fixed in:** v0.5.7. The v0.3 and v0.1 lines are retired and have no release with the fix: their users should upgrade to the latest release. v0.5.7 ships for macOS on arm64 only: Linux is not a shipped target from v0.5.7 (ADR 0124, amendment of 2026-12-17), so Linux users, and Windows users through WSL 2, cannot upgrade; v0.5.6, the last Linux release, is affected, and no Linux release has the fix.
- **Summary:** kind: soundness. The body of an opaque predicate must be pure and cannot fail (`spec/03 §4`), and the checker already refused a named call of a function with `uses` or `fails` there. A call of a function value whose type has `uses`, or `fails` that no `attempt` or `if error use` clause handles, was accepted there, and so was a call of a function whose `uses of` or `fails of` argument performs operations or can fail. So an effect could run inside the body of an opaque predicate when `checked` evaluated it, under `una run` and in native executables, only with capabilities that the program held and that the run granted; no authority or label guarantee was broken. Each is now U2015. A predicate whose function parameter is pure is unchanged. Users of an affected release should upgrade; until then, give a function parameter of an opaque predicate a function type without `uses` or `fails`, or perform the operation before `checked` and pass its result in.
- **References:** #3086, `spec/03 §4`, ADR 0010, ADR 0042.

### UNA-SA-046: the field form `x.f` of a function whose parameter is `take` or `edit` skipped the convention check

- **Severity:** Low
- **Affected:** v0.3.0 through v0.5.6, in editions `0.2` and later. Run with the program of the summary, `const n = xs.eat` followed by a read of `xs`: accepted by v0.3.0 in edition `0.2`, on the macOS archive of its release record (the published v0.3.0 has Linux archives only), by v0.3.13 in editions `0.2` and `0.3`, and by v0.5.6 in editions `0.2`, `0.3` and `0.5`, while the same releases refused `eat(xs)` with U2020. Edition `0.4` and the releases between those run are inferred from them. The pre-release v0.2.0-alpha.3, the first with `take`, has no macOS archive and was not run. Pre-releases before v0.3.0 were not run.
- **Fixed in:** v0.5.7. The v0.3 line is retired and has no release with the fix: its users should upgrade to the latest release. v0.5.7 ships for macOS on arm64 only: Linux is not a shipped target from v0.5.7 (ADR 0124, amendment of 2026-12-17), so Linux users, and Windows users through WSL 2, cannot upgrade; v0.5.6, the last Linux release, is affected, and no Linux release has the fix.
- **Summary:** kind: soundness (ownership). `x.f` without parentheses is `f(x)` for a function of one parameter (`spec/04 §3`). For `f(x)` and `x.f()` the checker matches the argument against the parameter's convention, so a missing `take` or `edit` is U2020 (`spec/17 §3` rule 2). For the field form it passed `x` without that match. So with `eat(take xs: List[Int])`, `const n = xs.eat` was accepted and `xs` stayed readable after it was consumed, bypassing the affine rule of `take` (U2017). With `bump(edit t: Tally)`, `t.bump` reached elaboration and failed there as an internal error (U8001) instead of U2020. `take` is checked statically and leaves no trace at run time (`spec/17 §7`), so this was a missing diagnostic, not a memory error; no label or authority effect was found. The field form cannot carry a marker, so it is now U2020 at the receiver for every parameter declared `take` or `edit`, directly, in a chain such as `w.tally.bump`, and inside an expression; the message names the call to write, `eat(take xs)` or `edit t.bump()`. Users of an affected release should upgrade; until then, call a function whose parameter is `take` or `edit` as `f(take x)` or `edit x.f()`, never as `x.f`.
- **References:** #3083, #3200, `spec/04 §3`, `spec/17 §3` rules 2 and 3, `spec/17 §7`.

### UNA-SA-045: a call into a boundary written in the body of an opaque predicate or a kind's `where` skipped the release check, so a policy release ran without U3024

- **Severity:** High
- **Affected:** every published release from v0.1.0 through v0.5.6, at tier 1 (`una check`). Run on the release binaries with the conformance cases of the fix:
  - **A call into a boundary from an opaque predicate's body or a kind's `where`,** in editions `0.3` and later: accepted by v0.3.13 in edition `0.3` and by v0.5.6 in editions `0.3` and `0.5`, while the same releases refused the call written in a function body with U3024. v0.3.13 is the first release that checks calls into a boundary, so this part affects v0.3.13 through v0.5.6.
  - **A direct call of a `via` function in a predicate's body,** in every edition: accepted by v0.1.0 in edition `0.1`, by v0.3.13 in editions `0.1` and `0.3`, and by v0.5.6 in editions `0.1`, `0.3` and `0.5`, while v0.1.0 and v0.3.13 refused the call written in a function body with U4005.
  - The releases between those run, and edition `0.4`, are inferred from them.
- **Fixed in:** v0.5.7. The v0.3 and v0.1 lines are retired and have no release with the fix: their users should upgrade to the latest release. v0.5.7 ships for macOS on arm64 only: Linux is not a shipped target from v0.5.7 (ADR 0124, amendment of 2026-12-17), so Linux users, and Windows users through WSL 2, cannot upgrade; v0.5.6, the last Linux release, is affected, and no Linux release has the fix.
- **Summary:** kind: authority. A call into a boundary from which a policy call is reachable is U3024 at the call (`spec/07 §6`, ADR 0093 rule 8), so a release of a trusted module's policy is written and reviewed where it happens. The checker records those crossings only where it reports authority, and it did not report authority while it checked the body of a predicate, a kind's `where` clause or a function's clauses. So a call into a boundary written in the body of an opaque predicate, which `checked` runs, or in a kind's `where` predicate, reached the policy's release with no U3024 and with no ceiling check (U3021) on what its arguments grant. The same skip let a predicate in a trusted module call that module's `via` function directly, without its policy, and so without the release's purpose and owner (U4005, `spec/07 §5` rule 3). Now a call into a boundary is a crossing wherever it is written: U3024 and U3021 apply in predicate bodies, lambdas in them, `where` clauses, `requires` and `ensures` and operation conditions, and a direct call of a `via` function is U4005 everywhere. Users of an affected release should upgrade; until then, do not call into a boundary from the body of an opaque predicate or a kind's `where`: make the call in a function, where the release is checked; and call a policy, never its `via` function, in a predicate's body.
- **References:** #3080, #3198, `spec/07 §5`, `spec/07 §6`, `spec/03 §4`, `spec/06 §6`, ADR 0093.

### UNA-SA-044: the dependency review and report said `uses nothing` for a package that runs a capability through a `uses of` parameter

- **Severity:** Low
- **Affected:** v0.4.0, v0.5.0, v0.5.1, v0.5.2, v0.5.3, v0.5.4 and v0.5.5, in editions `0.4` and `0.5`, for path dependencies: the review of `una ita lock`, `una ita add` and `una ita update`, and the `dependencies` of `una report`, human and `--json`. Reproduced on v0.4.0 and v0.5.5; v0.5.0 to v0.5.4 are taken as affected because the code of both views is unchanged between v0.4.0 and v0.5.5, and were not run. v0.3.17 has no `una ita` and is not affected.
- **Fixed in:** v0.5.6.
- **Summary:** kind: an under-stated authority review. A dependency's function can take a function parameter with a `uses of` clause (ADR 0062). A root that calls it with a lambda that uses one of the root's capabilities, for example `repeat(fn(line) -> @console.print(line))`, lets the dependency run that capability, when and as often as its code chooses, during the call. The checker counts the lambda against the ceiling the root writes for the dependency in `ita.una` (`spec/05 §4` rule 5): with no `may` line for that capability the call is refused with U3021, and the callback cannot be kept after the call (U3006). So no program gained authority beyond the root's own code and its `may` lines. But the dependency's `uses`, which the consent review prints before `una ita lock` writes the lock and which `una report` prints per dependency, counted only the explicit `uses` of the package's functions and handlers, not their `uses of` clauses. Such a package was shown as `uses nothing`, `dependencies[].authority` and `changes[].authority` in `--json` were empty, and an upgrade of a dependency that started to run the root's capabilities through a `uses of` parameter was re-locked with no consent flag and a review that said `uses nothing`. Now each `uses of p` clause of a public function is listed as `of <module>.<function>.<p>` (#2981); the lock records what each path package uses, in lock format 2, and `una ita lock` refuses a wider use, `uses of` included, with U7009 until `--accept-use <package>` accepts it (#2952, ADR 0122 amendment of 2026-12-10); `una report --json` is `una.report/3` and every `una ita --json` document is `una.ita/2` (#3000). Users of an affected release should upgrade; until then, before accepting a dependency or an upgrade, read its `pub` functions for `uses of` clauses, or the `authority` section of `una report`, which lists them per function, and keep each `may` line to what the dependency is meant to run.
- **References:** #2947, #2981, #2952, #3095, #3000, `spec/05 §4`, `spec/13 §6`, `spec/30 §10`, `spec/30 §12`, ADR 0062, ADR 0122.

### UNA-SA-043: a `checked` predicate that read a labeled module constant failed publicly

- **Severity:** High
- **Affected:** v0.5.2, v0.5.3, v0.5.4 and v0.5.5, in edition `0.5`. Reproduced on v0.5.5; v0.5.2 to v0.5.4 are inferred from the code, which did not count names other than locals in the label of a `checked` failure, and were not run. Module constants first shipped in v0.5.2; editions `0.1` to `0.4` have none.
- **Fixed in:** v0.5.6.
- **Summary:** `checked(a, φ) else fail C` fails when φ is false, so its failure reveals whether φ holds. Its failure took the labels of `a` and of the locals φ reads (ADR 0089, UNA-SA-011). A module constant (ADR 0126) is not a local, so with `const limit: secret Int`, `checked(x, it < limit)` failed under a `public` program counter, and a caller could find the constant by bisection, one bit per call. A predicate declared with a labeled result whose body read the constant carried the same leak through its call, and a predicate called in method syntax was not counted at all. Now the failure of `checked` also takes every label of the declared type of each module constant its predicate reads, the label of the declared result of each predicate it calls, and the label of the predicate's own type (ADR 0089 amendment of 2026-12-10, `spec/10 §13.5`): such a `checked` is U4002. In every edition, a `checked` whose predicate calls a predicate with a labeled result is refused too. Users of an affected release should upgrade; until then, compare only against `public` constants or parameters in a `checked` predicate, or return a labeled result instead of failing.
- **References:** #2892, #3070, ADR 0089 (amendment of 2026-12-10), ADR 0126, `spec/10 §13.5`, UNA-SA-011.

### UNA-SA-042: a call of a `uses of` parameter inside `within` or `first of` escaped the timing floor, so `secret` timing decided whether its effects happened

- **Severity:** Critical
- **Affected:** v0.4.0, v0.5.0, v0.5.1, v0.5.2, v0.5.3, v0.5.4 and v0.5.5, in editions `0.4` and `0.5`, under `una run` and in native executables. Each of these releases was checked on its release binary, for `within` and for `first of`, with packages of edition `0.4`; edition `0.5` is inferred from the cumulative edition. Releases before v0.4.0 have no `within` and no `first of` and are not affected.
- **Fixed in:** v0.5.6.
- **Summary:** kind: information flow (timing). Inside `e within d` and a branch of `first of`, a deadline or a race can cut the code before its effects happen. So every call with effects there is checked as if it ran under the program counter joined with the timing label of the bounded code, the timing floor (ADR 0117 IF2 and IF3, `spec/27 §5` rule 8, `§6` rule 8): a call of a parameter whose type writes `uses @console: Console[print]` was refused with U4002 under a `secret` deadline. A call of a `uses of` parameter was checked only against the program counter: its type writes no `uses`, so the floor never saw it. A function that took `step: fn() -> Unit` with `uses of step` could run `attempt step() within limit * millisecond` with `limit` `secret`, and the same held when the parameter was called in a lambda given to a prelude function or passed on to one, and in a branch of `first of` beside a `secret`-timed branch. Whether the effects of the caller's argument happened, such as a print to a `public` console or a request, then revealed `secret` timing to whoever saw those effects, for any effect, not only `Http`. Memory safety and authority were not affected. Now the effects of a `uses of` parameter are bounded by `public` under the floor as under the program counter, so a call of it, or passing it on to a callee, inside a `within` or a `first of` is refused with U4002 at the parameter. Users of an affected release should upgrade; until then, do not call a `uses of` parameter inside a `within` or a `first of`: call it before or after the bounded code. A related route, a host `Http` request made through a function value under a deadline, is UNA-SA-041.
- **References:** #2922, #2923, UNA-SA-041, `spec/27 §5`, `spec/27 §6`, `spec/07 §7`, ADR 0117.

### UNA-SA-041: a deadline did not count every wait it cuts, so `secret` timing decided the outcome of an `Http` request, an `acquire` or a `next`

- **Severity:** High
- **Affected:** v0.4.0, v0.5.0, v0.5.1, v0.5.2, v0.5.3, v0.5.4 and v0.5.5, in editions `0.4` and `0.5`, at tier 1 (`una check`), under `una run` and in native executables. The three routes have the same range: `within`, `for ever within`, `std.limit` with its `acquire` and the `HttpServer` capability with its `next` all first shipped in v0.4.0, and no earlier release has them.
  - **An `Http` request made through a function value or a `uses of` parameter:** each of the seven releases was checked on its release binary, with packages of edition `0.4`.
  - **`acquire` of `std.limit` under a `within` or a `for ever within`:** accepted by v0.4.0, v0.5.0 and v0.5.4 in edition `0.4`, and by v0.5.4 and v0.5.5 in edition `0.5`, on their release binaries; v0.5.1 to v0.5.3 are inferred from these runs.
  - **`HttpServer.next` under a `for ever within`:** accepted by the same releases, in the same editions; v0.5.1 to v0.5.3 are inferred.
  - That the engines cut these waits at the deadline is the specified behavior of v0.4.0 (`spec/27 §5`, `spec/27 §10`, `spec/31 §1`) and was not run on a release binary.
- **Fixed in:** v0.5.6.
- **Summary:** kind: information flow (timing). A deadline cuts the operations that wait: past the deadline of a `within` or a `for ever within`, a waiting `Http` request fails at once, unsent, with `HttpError.TimedOut`, a waiting `acquire` of `std.limit` fails with `RateLimited`, and a waiting `HttpServer.next` fails with `TimedOut`. So the code under a deadline must not be timed by data above what the failure of such an operation accepts, if it can reach one (ADR 0116 IF8, `spec/26 §7` rule 5, `spec/27 §5`). The checker counted only `Http`, and found its operations only through named calls and operations written at the site. Three routes were accepted. A `for ever within` over a function value typed `uses @http: Http[get]`, or a `within` or a `for ever within` over a `uses of` parameter, that did `secret` work and then `@http.get`: whether the request was sent, and whether it failed with `TimedOut`, told the peer, and any `internal` sink given the outcome, one bit per iteration. A `within` or a `for ever within` whose `secret`-timed body reached `acquire`: whether it found a token or failed with `RateLimited`, `internal`, followed the secret. And a `for ever within` whose `secret`-timed body reached `next`: whether it delivered a request or failed with `TimedOut`, an outcome that is `public` and that the loop could print, followed the secret. A `within` over a typed function value was still refused, by the timing floor (U4002). Memory safety and authority were not affected. Now the interruptible operations are one closed list, `Http`, `acquire` and `next`, each bounded by the failure label it declares, and the operations of every lambda and of every function named as a value count wherever a function value is called; such a program is refused with U4001 at the deadline, and a `within` or a `for ever within` that can reach `next` is refused in every server package (ADR 0116 amendment of 2026-12-09). Users of an affected release should upgrade; until then, keep `secret` work out of any `within` or `for ever within` whose code can reach `Http`, `acquire` or `next`, directly, through a function value or through a `uses of` parameter, and take requests in a plain `for ever`. A related route, a call of a `uses of` parameter that escaped the timing floor of `within` and `first of` for any effect, is UNA-SA-042.
- **References:** #2866, #2921, #2926, UNA-SA-042, `spec/26 §7`, `spec/27 §5`, `spec/27 §10`, `spec/31 §1`, ADR 0116, UNA-SA-027.

### UNA-SA-040: a policy could release a function written in its `via`, and every later call of that function lowered labels outside the policy

- **Severity:** High
- **Affected:** every published release from v0.1.0 through v0.5.5, in every edition, at tier 1 (`una check`). Run on the release binaries: a package whose trusted policy releases `fn(t) -> t`, applied by untrusted code to two `secret` texts that it prints, was accepted by v0.1.0 and v0.1.13 in edition `0.1`, by v0.3.14 and v0.3.17 in edition `0.3`, by v0.4.0, v0.5.0 and v0.5.4 in edition `0.4`, and by v0.5.4 and v0.5.5 in edition `0.5`, while the same releases of the v0.1 and v0.3 lines refused printing one of the secrets directly (U4003). The exemption at fault is in every release from v0.1.0; the releases between those run are inferred from them.
- **Fixed in:** v0.5.6. The v0.3 and v0.1 lines are retired and have no release with the fix: their users should upgrade to the latest release.
- **Summary:** no label is checked inside a policy's `via` function (`spec/07 §5` rule 3), and a lambda written there inherited that exemption. A policy whose `to` was, or held, a function type could therefore release such a lambda: `to fn(secret Text) -> Text` with a `via` returning `fn(t) -> t`, or a record of `to` with a field `reveal: fn(secret Int) -> Int`, or a variant of the `via`'s error kind carrying one. Code outside the trusted module called the policy once, on any value, then applied the released function to any `secret` value, as many times as it chose, and printed the `public` result. Each application lowered a label without the policy: its premises were not checked, and the build report listed only the one policy call (`spec/07 §5` rules 2 and 5). It needs a trusted module that declares such a policy. Memory safety and authority were not affected: a released function could not have effects. Now a policy whose `from`, `to`, `via` error kind or permitted operations hold a function type at any depth is refused with U4005, and a lambda written in a `via` body is checked for labels as in any other function (ADR 0038 amendment of 2026-12-09, `spec/07 §5` rule 9). The same release refuses a `via` that puts itself in the value it releases (#2880). Users of an affected release should upgrade; until then, check every trusted module: no policy's `to`, `from` or `via` error kind should be or hold a function type, and a `via` body should not return or fail with a function value.
- **References:** #2870, #3029, #2880, `spec/07 §5`, ADR 0038 (amendment of 2026-12-09).

### UNA-SA-039: a user handler of `Keys` could answer `hmac` from its own `secret` state, and the caller saw the result as `internal`

- **Severity:** High
- **Affected:** every published release from v0.1.0 through v0.5.5, in every edition, at tier 1 (`una check`). Run on the release binaries: the program was accepted by v0.1.0 and v0.1.13 in edition `0.1`, by v0.3.14 and v0.3.17 in edition `0.3`, by v0.4.0, v0.5.0 and v0.5.4 in edition `0.4`, and by v0.5.4 and v0.5.5 in edition `0.5`, while the same releases of the v0.1 and v0.3 lines refused a direct flow of the secret to `internal` (U4001). The rule at fault is in every release from v0.1.0; the releases between those run are inferred from them.
- **Fixed in:** v0.5.6. The v0.3 and v0.1 lines are retired and have no release with the fix: their users should upgrade to the latest release.
- **Summary:** the result of `@k.hmac(key_name: n, data: d)` is labeled `internal ⊔ ℓ(d)` (`spec/14 §3`, ADR 0039), and a handler cannot lower a label (`spec/05 §3` rule 6). A user handler of `Keys` was checked as if its answer could carry any label, but at the call site the result was labeled from `data` alone, and nothing raised it by the labels of the arguments the handler was installed with. So `handler salted(salt: secret Text) for Keys`, whose `hmac` answered with one of two host hashes chosen by `salt`, installed by `digest() with @keys = salted(salt: t)` for a `secret` `t`, gave an `internal Hashed` that depended on `t`; comparing it with a known hash returned a bit of `t` as an `internal Bool`, and `una check` exited 0 with no diagnostic. One installation per call can read out a low-entropy secret. Memory safety and authority were not affected, and the value stayed at `internal`: making it `public` still needed a policy. Now the handler's `data` has a symbolic label of its own, and the answer must lie within `internal` joined with it: an answer that depends on the handler's own parameters, or on an answer it receives, above that is refused with U4001 in the handler (ADR 0039 amendment of 2026-12-10). Users of an affected release should upgrade; until then, do not install a user handler of `Keys` with arguments labeled above `internal`, and check that every `hmac` operation of a `Keys` handler answers from `key_name` and `data` only.
- **References:** #2865, #2954, `spec/14 §3`, `spec/05 §3`, ADR 0039 (amendment of 2026-12-10), UNA-SA-032.

### UNA-SA-038: a handler granted on through a policy's `via` was not charged against the ceiling it reached

- **Severity:** High
- **Affected:** v0.3.14 through v0.5.5 for a boundary (edition `0.3` and later), and v0.4.0 through v0.5.5 for a dependency. Found from the code that the fix changes, which is the same at v0.3.14 as before the fix; no release binary was run. v0.3.11 to v0.3.13, which have boundaries and charged no handler granted on by name on any path, are inferred and were not run.
- **Fixed in:** v0.5.6. The v0.3 line is retired and has no release with the fix: its users should upgrade to the latest release.
- **Summary:** a handler installed outside a call into a boundary, and granted on to it by name, counts as a handler granted directly: its own `uses` must lie within the boundary's ceiling (ADR 0093 rule 15, `spec/05 §4` rule 5). A policy call runs its `via` on the caller's bindings (`spec/07 §5`), but the checker never linked the via's bindings to the caller's. So a handler installed outside, such as a `Console` handler that writes a file, reached a dependency or a boundary module whose ceiling is `may Console[print]` through a policy's `via` with its `Files[write]` uncounted: `una check` and `una run` exited 0, and the dependency chose the content of the file write. The same chain with the `via` called directly was refused with U3021. In program code, the same release refuses such a policy call with U4009 (UNA-SA-032); a handler that only a test's `given` installs remained open. Now a policy call links the via's bindings as a direct call does, and the installation is refused with U3021, or with U3024 when the handler's operations reach a release. Users of an affected release should upgrade; until then, do not install a handler, by `with` or by a test's `given`, around code that calls a policy whose `via` reaches a boundary or a dependency, unless the handler's own `uses` lie within that ceiling.
- **References:** #2857, ADR 0093, `spec/05 §4`, `spec/07 §5`, UNA-SA-032.

### UNA-SA-037: a `drive` or `serve` module inside a boundary or in a dependency ran with the run's grants, past its ceiling

- **Severity:** High
- **Affected:** v0.4.0, v0.5.0, v0.5.1, v0.5.2, v0.5.3, v0.5.4 and v0.5.5, in editions `0.4` and `0.5`. Found from the code that the fix changes, which is the same at v0.4.0 as before the fix; no release binary was run. No release before v0.4.0 has a `drive` or `serve` section.
- **Fixed in:** v0.5.6.
- **Summary:** the host calls `init`, `step`, `handle` and `on_stop` of the module that a `drive` or `serve` section of `ita.una` names with the run's grants by name, as it calls `main`. A call into a boundary must grant only what lies within its ceiling (`spec/05 §4` rule 5), and only the root's modules run with the run's grants (`spec/30 §12` rule 5). The `run entry` was refused inside a boundary or in a dependency (U7008), but the `drive` and `serve` modules were not. So a dependency whose ceiling has no `may` line, or a module inside a `boundaries` extent, could use every host capability granted to the run: `una check` exited 0, `una run` printed from the dependency, and `una report --json` showed an empty effective ceiling. The run never exceeded what the operator granted. Now such a module is refused with U7008 at its `module` line, and `una check`, `una run` and `una build` refuse the package. Users of an affected release should upgrade; until then, name in `drive` and `serve` only a module of the root package outside every boundary, and check the `module` lines of every package they run.
- **References:** #2854, `spec/05 §4`, `spec/30 §12`, `spec/26 §2`, `spec/31 §7`, ADR 0093, ADR 0122.

### UNA-SA-036: the length frame after `for ever ... on stop` ignored `on stop`, so tier 1 proved a false index or divisor

- **Severity:** High
- **Affected:** v0.4.0, v0.5.0, v0.5.1, v0.5.2, v0.5.3, v0.5.4 and v0.5.5, in editions `0.4` and `0.5`, at tier 1 (`una check`), under `una run` and in native executables. Found from the code that the fix changes, which is the same at v0.4.0 as before the fix; no release binary was run. `for ever ... on stop` first shipped in v0.4.0.
- **Fixed in:** v0.5.6.
- **Summary:** after a loop, tier 1 assumes that a list or array the loop body keeps at its length still has its length from before the loop (ADR 0071, `spec/17 §5` rule 3). After `for ever ... on stop`, the bindings are the state that `on stop` returns (`spec/26 §5` rule 6), and that block can change a length, but the frame was computed from the body alone. With `var a = array([1, 2])` and an `on stop` that set `a = array([7])`, `a.get(index: 1)` after the loop was proven and then stopped with U8001, in the interpreter and in a native build; an `append` in `on stop` made a proven non-zero divisor zero. Memory safety was not affected: the access stopped with U8001. Now the frame after such a loop holds of a binding only when `on stop` also returns it at the length it received, and a use that relied on it is refused with U5002, since the length is unknown. Users of an affected release should upgrade; until then, guard every use of a length after a `for ever` loop with `on stop` by an `if` on that length.
- **References:** #2855, `spec/17 §5`, `spec/26 §5`, ADR 0071, UNA-SA-026.

### UNA-SA-035: a function value stored into a collection was not checked against the collection's function type

- **Severity:** High
- **Affected:** v0.3.15 through v0.5.5 for `Map` (edition `0.3` and later, and `0.2`, which has `Map`); v0.4.0 through v0.5.5 for `HashMap`, `Stack`, `Queue` and `PriorityQueue`. Found from the code that the fix changes; no release binary was run. v0.3.0 to v0.3.14, for a function with a refined parameter stored into a `Map`, are inferred and were not run.
- **Fixed in:** v0.5.6. The v0.3 line is retired and has no release with the fix: its users should upgrade to the latest release.
- **Summary:** a value that flows into a function type carries one `refinement` obligation for each refinement of the target's result that the value's result lacks, and for each refinement of the value's parameters that the target's parameters lack (`spec/12 §3`, function types rule 1; ADR 0037 rule 2). The collection operations that store a value compared only the refinements of the stored value's own position, so `edit m.set(key:, value:)` on a `Map` or `HashMap`, `push` on a `Stack`, `Queue` or `PriorityQueue`, and a queue's `push_front` stored a function without that check. `zero(x: Int) -> Int = 0`, stored as `fn(Int) -> Pos`, directly or nested as `Option[fn(Int) -> Int]`, was read back as a function that returns `Pos`, tier 1 proved `100 / g(5)`, and the run stopped with U8001, division by zero. A `fn(Pos) -> Int` stored as `fn(Int) -> Int` passed the same way. Memory safety was not affected: the interpreter stopped at the division. Now each store carries the obligations of the function type, and such a program is refused with U5001 at the stored value. Users of an affected release should upgrade; until then, bind a function to an annotated `const` of the collection's function type before storing it, which is checked.
- **References:** #3058, `spec/12 §3`, `spec/21 §2`, `spec/28`, ADR 0037, ADR 0103.

### UNA-SA-034: an `attempt` whose `Result` held a refinement got no obligation, so tier 1 used a false fact as proven

- **Severity:** High
- **Affected:** every published release from v0.1.0 through v0.5.5, at tier 1 (`una check`). A function type at the `Ok` position, such as `Result[fn(Int) -> Int, E]` filled from a function that returns `fn(Pos) -> Int`, in every edition. A refinement at the top of the `Ok` position or nested in it, such as `Result[Pos, E]` or `Result[List[Pos], E]`, from v0.3.15, in editions `0.3` and later: earlier releases refuse a refined type argument (U2002). Run on the release binaries: the function-type form was accepted, with its division listed as proven, by v0.1.0 and v0.1.13 in edition `0.1` and by v0.3.14 and v0.3.17 in edition `0.3`; the nested form was accepted by v0.3.17 in edition `0.3`, by v0.4.0, v0.5.0 and v0.5.4 in edition `0.4`, and by v0.5.4 and v0.5.5 in edition `0.5`, and refused with U2002 by v0.3.14. The releases between those run are inferred from them. The run-time failure (U8001) was shown on development builds only.
- **Fixed in:** v0.5.6. The v0.3 and v0.1 lines are retired and have no release with the fix: their users should upgrade to the latest release.
- **Summary:** when the value of an `attempt` flowed into a `Result` type refined at its `Ok` position, such as `Result[Pos, E]`, `Result[List[Pos], E]` or `Result[fn(Int) -> Pos, E]`, tier 1 generated no obligation that the attempted function's values satisfied that refinement (`spec/12 §3`), and then used the refinement as a fact. In `const y: Result[List[Pos], Oops] = attempt g(n)`, where `g` returns `[0]`, tier 1 listed the division `100 / p` over the elements as proven, and the run stopped with U8001, division by zero. The same held for an `if` block branch, a `when` arm, an assignment, a function's result, a lambda's body, the branches of `first of` and the tasks of `together for`. Memory safety was not affected: the interpreter stopped at the division. Now each normal return of the attempted call flows into the `Ok` position at the `attempt`, nested positions and function types by variance, and a program that relied on the missing check is refused with U5001 there; any other path with no value that reaches a refinement is refused with U5002. An attempted function whose result type or `ensures` carries the refinement is accepted as before. Users of an affected release should upgrade; until then, do not rely on a refinement at the `Ok` position of a `Result` that an `attempt` produced unless the attempted function's declared result type or `ensures` carries it.
- **References:** #2858, `spec/12 §3`, ADR 0103, ADR 0037.

### UNA-SA-033: a caller's `within`, `first of` or `together` could cancel a started task that held a reply right, so the status a peer read followed `secret` timing

- **Severity:** High
- **Affected:** v0.4.0, v0.5.0, v0.5.1, v0.5.2, v0.5.3, v0.5.4 and v0.5.5, in editions `0.4` and `0.5`, in a program that serves HTTP (`HttpServer`), at tier 1 (`una check`), under `una run` and in native executables. Reproduced on v0.5.5 in edition `0.5`: a deadline gave the leak under `una run`, and a race gave it in a native executable. v0.4.0 to v0.5.4 are inferred from the code and were not run.
- **Fixed in:** v0.5.6.
- **Summary:** when a task that holds a reply right ends without replying, the host answers the peer itself: `500` when the task returned, `503` when it was canceled or cut by `within` (`spec/31 §1` rule 5 item 5). IF6 (item 6) checked only the program counter and the timing floor in the body that holds the `start`. A `tasks` statement cannot stand inside a `within` expression or a branch of `first of`, so the `start` is always in a callee, where the timing floor is empty. So a function that started a task holding an `Exchange` and then did work timed by a `secret` key, called inside a caller's `within` or `first of`, was accepted; whether the deadline or the race canceled that task followed the secret, and the peer read `503` for one key and `500` for another. A branch of `together` that fails after work whose time `secret` data decide, and a `tasks` block that fails after such work, did the same. Now IF6 joins, at each `start` that moves reply rights and at each `next`, the timing floor around every call that reaches it and the timing of every failing `together`, `together for` or `tasks` statement that can cancel it, and such a program is refused with U4003 (ADR 0123 amendment of 2026-12-09). Users of an affected release should upgrade; until then, do not call a function that starts a task holding a reply right inside a `within` expression, a branch of `first of`, or a `together` or `tasks` statement that can fail after work on `secret` data.
- **References:** #2856, `spec/31 §1`, `spec/27 §5`, `spec/27 §6`, `spec/27 §11`, `spec/19 §3`, ADR 0123 (amendment of 2026-12-09), ADR 0117.

### UNA-SA-032: a handler installed around a policy call chose what the policy's `via` released

- **Severity:** Critical
- **Affected:** every published release from v0.1.0 through v0.5.5, in every edition, at tier 1 (`una check`) and under `una run`. Reproduced on v0.5.5 in edition `0.5`. Earlier releases, other editions and native executables are inferred from the code and the specification and were not run.
- **Fixed in:** v0.5.6. The v0.3 and v0.1 lines are retired and have no release with the fix: their users should upgrade to the latest release.
- **Summary:** a policy's `via` function runs with the capabilities of its caller (`spec/05 §3` rule 4), and no label is checked inside it (`spec/07 §5` rule 3). Code outside the trusted module could therefore install its own handler around a policy call, as in `pseudonym(t) with @keys = chooser(n: n)`, around a function that makes the call, or inside a function value, and the `via` called that handler instead of the host's `Keys`. A user handler of `Keys` could answer `hmac` with a result that carries the label of `data` (ADR 0039 rule 3), so the handler could branch on the secret and return one of two hashes it had computed; the policy then released that answer at its `to` label, `public` included. Comparing it with a hash of a known value gave a `Bool` at the `to` label: any predicate of the secret that the caller chose, not the keyed hash the policy declares. Run in a loop, such a program printed the length of an `internal` file. This is the shape of the specification's own policy example (`spec/07 §5`). Now a call of a policy whose `via` uses a capability is refused with U4009 when the package names a handler of that capability outside the handler's declaration and its tests, for every capability, not only `Keys` (`spec/07 §5` rule 8); a handler installed only by `given` in tests is charged by the fix of UNA-SA-038, and the host's `Keys` is unchanged. Users of an affected release should upgrade; until then, review every handler in the package, and in its dependencies, that serves a capability used by a `via` function, such as `Keys`, and do not install one around code that calls a policy.
- **References:** #3058, ADR 0039, ADR 0098, `spec/05 §3`, `spec/07 §1`, `spec/07 §5`, UNA-SA-038, UNA-SA-039.

### UNA-SA-031: a lambda given for a `uses of` parameter ran under the label a type variable had before a later argument raised it

- **Severity:** High
- **Affected:** every published release from v0.3.0 through v0.5.5, in the editions from `0.2` on that each serves, at tier 1 (`una check`) and under `una run`. Reproduced on v0.5.5 in editions `0.2`, `0.3`, `0.4` and `0.5`; earlier releases are inferred from the code and were not run. The v0.1 line, edition `0.1`, has no `uses of` and is not affected; the pre-release v0.2.0-alpha.3 applied no such raise at all, which is UNA-SA-002.
- **Fixed in:** v0.5.6. The v0.3 line is retired and has no release with the fix: its users should upgrade to the latest release.
- **Summary:** a lambda or a function given for a parameter that a `uses of` or `fails of` clause names runs under the labels of the type arguments of the call (ADR 0067, `spec/07 §7` rules 8 and 9). The checker resolved that label once, when it checked that argument, and never again. A later argument of the same call could raise the type variable after that, and lambdas are checked last, so a lambda's own result could raise it too. In `pick(0, f: fn(x) -> @console.print("{x}"), g: fn() -> s)`, where `pick[T: Ord]` calls `f(a > b)` with `b = g()`, `T` was `public` when `f` was checked and `secret` once `g` was, and the program printed a decision on `s`. A named function given for `f`, and an `of` parameter passed on, leaked the same way. Now the label is resolved again once the declaration is typed, and a call whose final label is not below the one its argument was checked under is refused: U4003 at a lambda that performs effects, U4002 at a lambda that only fails, at a function value, and at an `of` parameter passed on. Users of an affected release should upgrade; until then, in a package that handles labeled data, do not give an effectful lambda or function for a `uses of` parameter of a generic function when another argument of the same call, or that lambda's own result, carries labeled values of the function's type variables.
- **References:** #2853, ADR 0067, ADR 0062, `spec/07 §7`, UNA-SA-002, UNA-SA-030.

### UNA-SA-030: a secret could reach a public reader through a generic call's function result or an unannotated lambda parameter

- **Severity:** High
- **Affected:** every published release from v0.1.0 through v0.5.5, at tier 1 (`una check`), under `una run` and in native executables, in every edition. Reproduced on v0.1.0, v0.1.13, v0.3.16, v0.5.2 and v0.5.5 in edition `0.1`, and on v0.5.5 in editions `0.3` and `0.5`; v0.1.1 to v0.1.12 were not run.
- **Fixed in:** v0.5.6. The v0.3 and v0.1 lines are retired and have no release with the fix: their users should upgrade to the latest release.
- **Summary:** two flows were checked with labels that were not yet final. The result of a generic call used directly was checked before the type variables had their final labels: with `pass_on[V](f: fn(V) -> Int) -> fn(V) -> Int`, `pass_on(idf)(s)` or `apply(s, f: pass_on(idf))` let a `secret Int` reach a `public` parameter, which binding the result first refused. And a lambda parameter without an annotation, whose type holds a type variable, was not held to its labels when bound: its body could read it and then raise its variable, for lambdas given for `of` parameters, parameters of function type, and bodies that read the parameter and then raise. In both cases a program could pass secret data to a public output. Now every flow whose types hold a type variable is checked again with the final labels, and fails with U4001 at its value, and an unannotated lambda parameter is held to the type it had when it was bound, with any unsolved variable counted as `public` (`spec/07 §7` rule 2). This also refuses some programs that reveal nothing, such as an unannotated `fold` accumulator started from `[]` inside a generic function; annotating the parameter repairs them, and a precise rule that accepts them again is #3101. Users of an affected release should upgrade; until then, annotate every lambda parameter whose type holds a type variable.
- **References:** #2793, #2795, #3101, `spec/07 §7`.

### UNA-SA-029: una's output wrote hidden characters from package files and source raw to the terminal

- **Severity:** Low
- **Affected:** every published release from v0.1.0 through v0.5.4, in every edition, for the text of `una.toml` and `verification.lock`, file names, source excerpts, and una's rendering of source text (`una test`, `una core`, `una contract`, `una obligations`, `una trace`); from v0.4.0 through v0.5.4 also for `ita.una` and `ita.lock` and for the line of a started task that ended alone, in both engines; the `--trace` file of native executables from v0.2.0 through v0.5.4, and of `una run` from v0.4.0 through v0.5.4. Reproduced on v0.5.4 and v0.3.16.
- **Fixed in:** v0.5.5. The v0.3 and v0.1 lines are retired and have no release with the fix: their users should upgrade to the latest release.
- **Summary:** kind: terminal injection (#2156). Text that una did not write reached the terminal raw in its human output: ESC, BEL, NUL, CSI and OSC sequences, other C0 and C1 controls (U+009B, U+0085), direction overrides (U+202E), line and paragraph separators, zero-width characters and U+FEFF. Three paths were affected. A key or value of `una.toml`, `verification.lock`, `ita.una` or `ita.lock` that decodes to such a character, and a file name or source excerpt holding one, was printed raw in diagnostics, in load errors and in the text of `una report`, `una ita` and `una migrate` (#2603). A test name, a failed expectation's line or a value that `una test` printed, and a text literal or doc comment that `una core`, `una contract`, `una obligations` or `una trace` printed, wrote C1 controls, separators, zero-width characters and U+FEFF raw, and the `--json` documents carried them raw (#2633). The U6003 line of a started task that ended alone named its module's file raw in both engines, and the `--trace` file of `una run` and of executables held C1 controls, separators and U+FEFF of a value raw (#2638). So a crafted manifest, file name or source, for example in a dependency or a downloaded example, could set the terminal's title, clear or hide lines, on some terminals write the clipboard (OSC 52), or reorder text to disguise a message. No guarantee of a Una program is affected: labels, authority and verification are unchanged, and no data left the machine through una itself. Every text una renders itself now writes those characters as `\u{…}`, once, and only them, so the toolchain's own text is unchanged; excerpts show them as U+FFFD with every offset kept; every `--json` document and the trace file write them as `\u` escapes and decode to the exact text (`spec/13 §5`). A program's own output, such as `@console.print` under `una run` and the lines of an executable, is the program's and is written as it is. Users of an affected release should upgrade; until then, read the manifests, file names and sources of a package from an untrusted origin with a tool that shows control characters, or use `--json`, before running una on it in a terminal.
- **References:** #2603, #2633, #2638, #2156, `spec/13 §5`.

### UNA-SA-028: `una migrate` dropped an empty grant list, so a migrated package lost its check-time refusal of host capabilities

- **Severity:** High
- **Affected:** v0.4.0, v0.5.0, v0.5.1, v0.5.2, v0.5.3 and v0.5.4: `una migrate` of a package whose `una.toml` has `[run] grants = []`.
- **Fixed in:** v0.5.5.
- **Summary:** in `una.toml`, `[run] grants = []` states that the program gets no host capability (#925), so `una check` and `una build` refuse a `main` that uses one (U3012). `ita.una` cannot write an empty grant list. `una migrate` wrote no `run grants` line and reported no error, so the migrated package checked and built clean. At run time, `una run` and an executable still refuse a capability the operator does not grant with `--grant`, so a run is not given authority it was not granted. What was lost is the refusal at check and build time that the package had stated. Now `una migrate` refuses such a package and names the setting. It also reads back every setting of the `ita.una` it would write and refuses on any difference, so a migration can no longer drop, widen or default a setting. Users of an affected release should upgrade, and should check any package they migrated from a `una.toml` with `grants = []`, and add the grants they intend, or none of the capabilities, to its code.
- **References:** #2627, #925, `spec/30 §8`.

### UNA-SA-027: the schedule of rate-limited requests could follow secret data through a cycle of handlers

- **Severity:** High
- **Affected:** v0.4.0, v0.5.0, v0.5.1, v0.5.2, v0.5.3 and v0.5.4, in editions `0.4` and `0.5`, under `una run` and in native executables run with a limited grant (`http:...;N/second`).
- **Fixed in:** v0.5.5.
- **Summary:** a grant can limit how many requests a program makes per second (`L_lim`, `spec/27 §9`). It is accepted only when the code between two requests of one task is not timed by data above the grant's label. The check of that code (P11) summarizes handlers whose operations call each other through their capabilities as one unit. When it did so, it counted only the handlers inside that cycle and dropped the other handlers of the same capability. If one of those made the request, the program was accepted although `secret` work ran between its requests. Where the limit cut a request, whether the next request was cut depended on that work, and the program could send that bit out. Now every handler of the capability counts, and the program is refused with U4001. Users of an affected release should upgrade. Until then, do not combine a limited `http` grant with handlers whose operations call each other through their capabilities in a package that handles `secret` data.
- **References:** #2622, #2541, `spec/27 §9`, `spec/27 §11`, ADR 0116.

### UNA-SA-026: the condition of `for until` was trusted without proving its operations

- **Severity:** High
- **Affected:** v0.4.0, v0.5.0, v0.5.1, v0.5.2 and v0.5.3, every release with `for until`, in editions `0.4` and `0.5`: at tier 1 (`una check`), under `una run` and in the native executables that `una build` writes.
- **Fixed in:** v0.5.4.
- **Summary:** both engines run the condition `c` of `for until c decreases m` before each iteration (`spec/26 §4` rules 2 and 6), and it is code, not a clause (`spec/18 §2` rule 4), but the verifier read it only as a formula: an operation in `c` generated no `overflow`, `division` or `precondition` obligation. That covers a fixed-width operator, a narrowing conversion such as `to_u8()`, a unary `-`, a `/` or `mod` by a variable, a call with `requires`, and `Int` arithmetic in a `systems` package. A program that `una check` accepted at tier 1 could therefore use a fact that nothing proved, and the engines disagreed on it: with `x: U32`, `for until x * x > 5` wrapped the product in native code while the interpreter computed it exactly, so `spin(4000000000)` gave 4294967295 in an executable and 4000000000 under `una run`; with `x / d` and `d = 0`, the interpreter stopped with U8001 and the executable went on with a quotient of 0; and `for until x.to_u8() > 3` on `x = 256` stopped the interpreter with U8001 while the executable went on. Memory safety was not affected. The condition is now verified as code at the start of an iteration, as `stop when c` already was, and `spec/26 §4` rule 4 says so: such a program is now U5001 or U5002 at the operation, and a guard (`x > 1000000000 or x * 4 > 10`, `requires d != 0`) makes it proven. A program accepted before can be refused now, in the safe direction. In the same release, native code aborts with U8001 where the interpreter does on such an excluded value, so an executable no longer goes on past one (#2461). In the native code of v0.4.0 to v0.5.1, an unproven fact of this kind could also, in principle, reach an `Int` operation that the build computes as a machine instruction without a tag test, whose result those releases did not retag (#2245, released in v0.5.2): an operand proven in the tagged range that was not could give a word that names another object of the heap. No such program was built. Users of an affected release should upgrade; until then, keep fixed-width arithmetic, narrowing conversions, division and calls with `requires` out of the condition of a `for until`, or guard them in it.
- **References:** #2460, #2461, #2245, `spec/26 §4`, `spec/18 §2`.

### UNA-SA-025: stalled `Http` name lookups each kept a thread, without a bound

- **Severity:** Availability
- **Affected:** `CHANGELOG.md` names no release. Every published release from v0.3.0 through v0.3.17, in both engines, in the editions that have `Http`: each request looked its host name up on a thread of its own, with no bound on their number. The v0.1 line has no `Http`.
- **Fixed in:** v0.4.0. The v0.3 line is retired and has no release with the fix (a cap of 64 lookup threads made on `release/v0.3`, #1576, was never released): its users should upgrade to the latest release.
- **Summary:** the system's resolver has no timeout, so `una-http` looked a name up on a thread that a request abandoned at its deadline and that lived until the resolver returned. Each request started such a thread. A program that kept requesting names under its grants whose lookups stalled, such as names from untrusted input under a slow or unreachable DNS authority, kept one thread for each request it gave up on, for as long as each lookup ran, so the threads of the process grew with the rate of its requests. From v0.4.0, lookups run on a lookup pool of a fixed number of threads started at once, requests of one name that wait at the same time share one lookup, and a pool holds O(peak waiting requests + threads) steps (#1148, #1265, `spec/24 §4` rule 2). A lookup that never returns still keeps its pool thread. Users of an affected release should upgrade; until then, do not request host names taken from untrusted input.
- **References:** #1575, #1576, #1148, #1265, `spec/24 §4`.

### UNA-SA-024: the order of started tasks' public events could follow data above `public`

- **Severity:** High
- **Affected:** v0.4.0 and v0.5.0, in editions `0.4` and `0.5`, under `una run` and in native executables run with `--virtual-time`. `CHANGELOG.md` names no affected release: tasks (`tasks` and `start`) exist only from edition `0.4`, which v0.4.0 first shipped, and the code of both defects is in v0.4.0 and v0.5.0. Neither was reproduced on a published archive.
- **Fixed in:** v0.5.1.
- **Summary:** In a program that starts tasks, the order in which the tasks' public events happen must not depend on data above `public` (`spec/27 §7` rule 4, `spec/27 §8` rule 5). Two paths broke it. A policy call runs its `via`, whose code the label rules do not check, and the checker did not record the call as a check point of the schedule (#2214): a `via` whose work depended on its argument ordered the public prints of started tasks by that argument, `secret` as well as `internal`, and the program was accepted with an empty report. And a `start` in code under a raised program counter took a place of its statement's bound, and quiet code that parked let the queued tasks run first (#1545, the S-40 remainder): the order of other tasks' public events followed `internal` data. Now a policy call is a check point, so a `via` given data above `internal` in a program that starts tasks is refused with U4002, and one given `internal` data is listed in the report's `information.timing`; a task started by quiet code is held by its statement, joins no queue and counts against no bound, so the public events keep the order of the same run without the quiet code, in both engines (ADR 0117 amendment of 2026-11-22). Native code under the real clock is out of model: its order across tasks is real time. A held task that runs longer than a turn while another task is ready remains a residual at `internal` (#1708). Users of an affected release should not release data above `internal` through a policy in a package that starts tasks, and should not start tasks in code that branches on `internal` data.
- **References:** #2214, #1545, #1708, `spec/27 §7`, `spec/27 §8`, ADR 0117.

### UNA-SA-023: a `Files` grant on the current directory was not confined against symbolic links

- **Severity:** High
- **Affected:** every published release from v0.1.0 through v0.4.0 under `una run`, and from v0.3.0 through v0.4.0 in the native executables that `una build` writes, in every edition. The code was read at v0.1.0, v0.1.13, v0.3.0, v0.3.15, v0.3.17 and v0.4.0, and the behavior reproduced on v0.3.15 in both engines.
- **Fixed in:** v0.5.0. The v0.3 and v0.1 lines are retired and have no release with the fix: their users should upgrade to the latest release.
- **Summary:** `Files` confines every path to its grant: each directory of the path is resolved with its symbolic links followed and must lie inside the granted prefix (`spec/14 §3` rules 2 and 3, `spec/13 §5`). A grant whose path names the directory it is relative to was held as the empty prefix, and the empty prefix skipped that check: a path under it was opened as the program wrote it, relative to the working directory, with no link check. The affected grants are `files:.`, `files:./` and `files:a/..` (any path that leaves no component once joined to its base) in a `--grant` flag of `una run` or of an executable, in an executable's embedded grants, and in `[run] grants` of a package run as `una run` or `una run .`; `files:..` in a package run as `una run <name>` from its parent; and, through the defect below, `files:../..` and its other spellings. A grant on a named directory, and a package run by a longer or absolute path, were confined correctly. Under an affected grant, a program could follow a symbolic link inside the granted directory out of it: read a file outside, create a new file outside, and overwrite an existing one, through a link to a directory or a final link to a file, within the user's file permissions. It takes a link that leaves the directory and a program that opens a path through it, which the path in the program's input can name: the threat that `spec/14 §3` rules 2 and 3 address. `..` and absolute paths in the program's path were refused as always. In the same releases, a grant path with two or more `..` lost one `..` for each later one, so `files:../../x` granted `./x` and `files:../../../x` granted `../x`: the operator's grant named another directory than it said, which this release also fixes. Such a directory was otherwise confined, except in the empty case above. Now, under every grant, a path is resolved inside the grant before it is opened, in both engines. Under a grant on the current directory, a final component that is a symbolic link is `Denied`, even one that stays inside; a dangling link and a link loop are `Denied` where they were `NotFound` or `Io`; a working directory whose canonical path cannot be computed gives `Denied`; and a grant path with two `..` now names the directory it says. An executable built by an affected release keeps the old behavior until it is built again with v0.5.0. Users of an affected release should name the package by an absolute path (`una run "$PWD"`), grant a named subdirectory or an absolute path rather than `.`, and not write a grant path with two `..`. Do not grant `Files` over a directory whose contents an untrusted party controls.
- **References:** #2144, #2149, #2135, #1459, `spec/13 §5`, `spec/14 §3`.

### UNA-SA-022: `Files` confinement opened a path whose directory existed but did not resolve

- **Severity:** High
- **Affected:** `CHANGELOG.md` names no release. The rule that was wrong is in the `Files` host of every tag from v0.1.0 on, so every published release before v0.4.0 is taken as affected: `Files.read` and `Files.write` under `una run`, and in the native executables of the releases that build them, in every edition. It was reproduced on macOS, where a canonical path stops resolving past 1024 bytes, and on Linux with glibc 2.39, past 4096 bytes. Systems with musl were not tested.
- **Fixed in:** v0.4.0. The v0.3 and v0.1 lines are retired and have no release with the fix (the fix made on `release/v0.3`, #1382, was never released): their users should upgrade to the latest release.
- **Summary:** `Files` resolves every intermediate directory of a path with its symbolic links followed and requires it to lie inside the granted prefix (`spec/14 §3` rule 2). When a directory did not resolve and was not itself a symbolic link, confinement took it for a directory that does not exist and left the lexical path to the operation, which then fails with `NotFound`. A directory that exists can also fail to resolve, for example when its canonical path is longer than the host takes although the path the program gave is short. The operation then opened the lexical path, and the operating system followed symbolic links below that directory that confinement never checked. A program granted `files:<dir>:read` or `write` could therefore read or write a file outside `<dir>` when the tree inside `<dir>` was arranged for it, which takes someone who can create directories and links there: the threat that `spec/14 §3` rules 2 and 3 address. The lexical path is now left to the operation only when a component does not exist or is not a directory; any other failure to resolve the directory is `Denied`, in both engines. An executable built by an affected release keeps the old behavior until it is built again. Users of an affected release should not grant `Files` over a directory whose contents an untrusted party controls. That is the behavior of v0.4.0. A later change, released in v0.5.0 and recorded in `CHANGELOG.md` as hardening (#1459), leaves the lexical path to no operation: when a directory does not exist, or a component of it is not a directory, confinement itself answers `NotFound`, or `Io`, and an operation is given only the canonical form of a directory resolved inside the grant, joined with the final component (`spec/14 §3` rule 2).
- **References:** #1380, #1381, ADR 0038 D9, `spec/14 §3`; #1459 for the later change.

### UNA-SA-021: a run's trace showed whether an operation failed although that decision was labeled

- **Severity:** Medium
- **Affected:** `CHANGELOG.md` names no release. The exposure was reproduced on v0.3.17, in the trace of `una run` and in the `--trace` of executables built by `una build`, and on v0.1.13, in the trace of `una run`; the decision has been labeled since v0.3.4 and v0.1.6 (ADR 0085, UNA-SA-008), so the releases of both lines from those on are taken as affected.
- **Fixed in:** v0.4.0. The v0.3 and v0.1 lines are retired and have no release with the fix (the fix made on `release/v0.3`, #1566, was never released): their users should upgrade to the latest release.
- **Summary:** the trace of a run redacted an operation's returned value by its label but wrote, in clear, whether the operation returned or failed, its failure variant and its payload, although the checker labels that decision (ADR 0085). The `internal` path of a `Files.write`, which the write's own event showed as `<redacted:internal>`, could therefore be recovered from that write's outcome or from the outcomes of later `Files.read`s of public paths, one bit per read; and in the v0.3 line the failure variant of an `Http` request, `Denied` or `Unreachable`, told whether an `internal` URL lay inside the grant. The program itself could not observe these values (U4003); only a reader of the trace could. `secret` data are not affected: these operations accept at most `internal`. An outcome whose label, the decision's joined with its failure type's and its result's, is above `public` is now written as `{"kind":"redacted","level":"internal"}`, and no text is built from it, in both engines and every edition. The traces of examples keep their outcomes in clear. Readers of run traces must accept the kind `redacted`: the outcomes of every `Http` request, `Files.read`, `Env.get` and `Keys.hmac`, and of every `Files` operation of a package whose file-state label is above `public`, are now redacted. An executable built by an affected release keeps the old behavior until it is built again. Users of an affected release should treat the run traces of programs that handle `internal` data as `internal`.
- **References:** #1552, #1562, S-45, ADR 0032 (amendment of 2026-11-06), ADR 0085, `spec/11 §5`, `spec/26 §6`.

### UNA-SA-020: writing a long integer as text took time quadratic in its digits

- **Severity:** Availability
- **Affected:** `CHANGELOG.md` names no release. Every published release before v0.4.0 writes an `Int` in decimal without a bound: by interpolation, `to_text` and `to_json`, and in the Una form of traces, outputs and failures.
- **Fixed in:** v0.4.0. The v0.3 and v0.1 lines are retired and have no release with the fix: their users should upgrade to the latest release.
- **Summary:** an `Int` has no bound, and a few multiplications build one of millions of digits, from a program's own arithmetic or from untrusted numbers it computes with. Writing such an integer in decimal took time quadratic in its digits, so one write could be made to spend that time; UNA-SA-016 bounded the parsing direction only. Both engines now refuse to write an `Int` of more than 4300 digits, the bound of parsing, decided in O(1) from the integer's bit length and before any conversion: the run aborts with U6003 at the interpolation, the call or the operation; the final value or failure of `main` aborts with no position, and a test's report names such a value instead of writing it. A program that writes integers within the bound is unchanged.
- **References:** #923, #1221, `spec/11 §7`. #1223 (ADR 0004 amendment of 2026-11-26) replaces the bound with a subquadratic conversion: from the release that includes it, an `Int` of any size is written in O(M(d) log d) for its d digits, the cost class of one multiplication of its size, after reserving the bytes of its text and conversion against the memory budget (U6003 when they do not fit); the bound of parsing (UNA-SA-016) stays.

### UNA-SA-019: the v0.1 proof cache accepted entries it had not written

- **Severity:** High
- **Affected:** every published release of the v0.1 line up to and including v0.1.12, at tier 1 (`una check`, the build report), in edition `0.1`. Releases from v0.2.0-alpha.3 on, including the v0.3 line, authenticate their cache (ADR 0064) and are not affected.
- **Fixed in:** v0.1.13.
- **Summary:** the v0.1 verifier kept the solver's answers in `.una/cache/proofs/` inside the package and reused any entry whose name matched a query. The name is a hash of `verification.lock` and of the query, both derived from the package itself, and the entries carried no authentication. A repository could therefore ship cache entries marking any proof obligation as proven, a false one included. Running `una check` in a clone of it then reported those contracts as proved without running the solver, and the build report counted them the same way. Entries now carry an HMAC-SHA-256 tag under a key that belongs to the user and lives outside the package (the file `UNA_PROOF_KEY` names, else `~/.una/proof-cache.key`, made on first use, readable by the user only). An entry without a valid tag is ignored and its query solved again, so caches written by earlier releases are rebuilt once. The build report names the key file instead of listing the cache as trusted. The key file is used only when it is a regular file with one link, owned by the user, granting nothing to group or others, of 16 to 4096 bytes; otherwise the cache is off.
- **References:** #1164, ADR 0064.

### UNA-SA-018: `una fmt` followed a symbolic link planted at its temporary file

- **Severity:** High
- **Affected:** every published release up to and including v0.3.16 and v0.1.12: `una fmt` in both lines, and `una fix` in the v0.3 line, in every edition.
- **Fixed in:** v0.3.17; v0.1.13.
- **Summary:** `una fmt` replaced a source file by writing a temporary file at a fixed name next to it (`.<name>.fmt-tmp`) and renaming it over the file. The write followed a symbolic link at that name. A repository can commit such a link, so running `una fmt` in a clone of it could overwrite any file the user can write, outside the repository, with text the repository chose, and leave the source file as a link to it. `una fix` in the v0.3 line used the same write, and the proof cache that `una check` keeps in `.una/cache/proofs/` wrote its entries the same way. The temporary file is now created exclusively, under a name unique to the write, so nothing already at that name is written through, and the proof cache stores nothing when `.una`, `.una/cache` or `.una/cache/proofs` is a link that leads outside the package. A source file that is itself a symbolic link is still formatted in place only when the file it resolves to is inside the package; a link leading outside it is refused. Users of an affected release should not run `una fmt` or `una fix` in a repository they do not trust until they update.
- **References:** #1160, #1161, #1162, #1163.

### UNA-SA-017: releasing a deeply nested value overflowed the interpreter's stack

- **Severity:** Availability
- **Affected:** every published release up to and including v0.3.16 and v0.1.12, in the interpreter (`una run`), in every edition. Native executables are not affected.
- **Fixed in:** v0.3.17; v0.1.13.
- **Summary:** the interpreter released a value that a function value closes over by recursion on the native stack, one level per level of nesting. A loop that nests values through function values, such as a kind `L(next: fn() -> F)` built two million levels deep, finished its work and then aborted `una run` with a stack overflow when the value was released, instead of ending normally. A program whose nesting depth followed untrusted input could be made to abort this way. Function values now release the values they close over and the handlers of their capabilities by the same worklist that releases records. The v0.1 line had no worklist at all, so its fix gives one to records and function values together. There, reaching the overflow at the default `--max-depth` took a value of about 650,000 levels, which costs quadratic time to build, and a lower `--max-depth` reached it sooner.
- **References:** #1071, #1076, ADR 0060 rule R5.

### UNA-SA-016: parsing a long integer from text took time quadratic in its digits

- **Severity:** Availability
- **Affected:** every published release up to and including v0.3.15 and v0.1.11: `to_int` in every edition, and `parse_int` from edition 0.2.
- **Fixed in:** v0.3.16; v0.1.12.
- **Summary:** `to_int` and `parse_int` converted a text of d digits to an `Int` in O(d²) time, so a program that parsed untrusted text could be made to spend quadratic time in one call. Both now refuse a text of more than 4300 digits, the sign excluded and leading zeros included, after one O(b) scan and before any conversion: `to_int` returns `None`, and `parse_int` fails with the new `ParseError` variant `TooLong`, the bound that JSON integers already had. A `when` over `ParseError` that names each variant without an `else` arm must now handle `TooLong`. The v0.1 line has no `parse_int`, so its fix bounds `to_int` alone.
- **References:** #914, #922, #1027, `spec/22 §4`, `spec/14 §1`, `spec/23 §3`.

### UNA-SA-015: an interpolated text pattern let a secret choose a branch or a public Bool

- **Severity:** High
- **Affected:** every published release up to and including v0.3.14 and v0.1.10, in every edition.
- **Fixed in:** v0.3.15; v0.1.11.
- **Summary:** a `when` arm `is "…"` and the expression `x is "…"` treated their text literal as a `public` constant, but a literal with interpolation is computed from the values it interpolates. With `s: secret Text`, a `when` over another value with an arm `is "{s}"` could choose the arm that prints, and `x is "{s}"` gave a `public` `Bool`, with no diagnostic. Interpolation in a pattern's literal is now U4008 in every edition; comparing with `==` gives a `Bool` that carries the value's label.
- **References:** #801, #803, `spec/07 §7` rule 3.

### UNA-SA-014: release archives named the account that built them

- **Severity:** Low
- **Affected:** every published release archive through v0.3.13 and v0.1.10.
- **Fixed in:** v0.3.14. The v0.1 line is retired and is not fixed: its users should upgrade to the latest release.
- **Summary:** each entry of a release archive carried the user and group names of the account that built it. The binaries in the archives were not affected. Archive entries are now owned by `0:0` with no user or group name, and `scripts/check-release.sh` checks the owners.
- **References:** #679, #689.

### UNA-SA-013: a function named as a value ran on the bindings where it was named, unchecked there

- **Severity:** High
- **Affected:** every release before v0.3.13 and v0.1.10.
- **Fixed in:** v0.3.13; v0.1.10.
- **Summary:** the checker took a named function value's `uses` only from the code that called it. A reference with no binding of a name its function uses was accepted and stopped the run, and a reference under one handler that was called under another was checked against the second and ran on the first. A reference now needs the function's `uses` where it is written: U3001, or U3003 where `uses` are declared empty.
- **References:** #565, #673, S-20, ADR 0093 amendment of 2026-10-14, `spec/05 §6` rule 7, `spec/11 §4`.

### UNA-SA-012: a policy call's failure was public whatever the policy's `to` label

- **Severity:** High
- **Affected:** releases before v0.3.7 and v0.1.9; `CHANGELOG.md` names no first affected release.
- **Fixed in:** v0.3.7; v0.1.9.
- **Summary:** a `via` function that failed on its `from` value let the caller see the failure as public, so a public branch on `attempt p(v)` revealed what it decided about a secret. The failure is now labeled `pc ⊔ ℓ(to)`.
- **References:** #496, S-18, ADR 0090.

### UNA-SA-011: a `checked` predicate's failure did not carry the labels of what it read

- **Severity:** High
- **Affected:** releases before v0.3.6 and v0.1.8; `CHANGELOG.md` names no first affected release.
- **Fixed in:** v0.3.6; v0.1.8.
- **Summary:** `checked(a, φ) else fail C` labeled its failure by `a` alone, so a predicate that read a secret, as `raw.len < limit` with a `secret` limit, failed publicly. The failure now carries every label that φ reads.
- **References:** #488, S-17, ADR 0089.

### UNA-SA-010: whether host text was valid UTF-8 could reach a public branch

- **Severity:** Medium
- **Affected:** releases before v0.3.5 and v0.1.7; `CHANGELOG.md` names no first affected release.
- **Fixed in:** v0.3.5; v0.1.7.
- **Summary:** `Files.read` failed and `Env.get` returned `None` on text that was not valid UTF-8, outcomes decided by `internal` content that a public branch could see. Both now abort the run with U6005.
- **References:** #460, S-16, ADR 0086, `spec/14 §3`.

### UNA-SA-009: an HTTP request's failure could reveal internal data the server received

- **Severity:** Medium
- **Affected:** releases before v0.3.4, in edition 0.2; `CHANGELOG.md` names no first affected release. The v0.1 line has no `Http`.
- **Fixed in:** v0.3.4.
- **Summary:** a server could decide `TooLarge`, `Protocol` or `TimedOut` by a request's body or header values, but the failure was labeled by the URL, the header names and the key name only. Every argument now labels it, so a request's failure is `internal`.
- **References:** #437, S-15, ADR 0085, `spec/24 §5`.

### UNA-SA-008: a write to a labeled path leaked through later file failures

- **Severity:** High
- **Affected:** releases before v0.3.4 and v0.1.6; `CHANGELOG.md` names no first affected release.
- **Fixed in:** v0.3.4; v0.1.6.
- **Summary:** whether a later read succeeded revealed whether a secret path had been written, in the same run or a later one. Every `Files` failure now also carries the package's file-state label.
- **References:** #436, S-14, ADR 0085.

### UNA-SA-007: executables and release archives named paths of the machine that built them

- **Severity:** Low
- **Affected:** releases before v0.3.3; `CHANGELOG.md` names no first affected release, and does not name the v0.1 line.
- **Fixed in:** v0.3.3.
- **Summary:** on macOS, `una build` kept the absolute path of the runtime library, usually with the home directory and the user name, in every executable, and release archives named paths of the machine that built them. Executables now link without debug information, and releases remap those paths.
- **References:** #382, S-13.

### UNA-SA-006: in edition 0.1, an annotation dropped a decision on `T` values

- **Severity:** Critical
- **Affected:** v0.1.0 to v0.1.4; edition 0.1 packages checked by releases of the v0.3 line before v0.3.2, whose first affected release `CHANGELOG.md` does not name.
- **Fixed in:** v0.3.2; v0.1.5.
- **Summary:** in a generic body, `let y: T = if a == b then p else q`, or a field `Hold[T]`, dropped the label of the comparison, which a later call could reveal. A decided value flowing into an annotation, a field or a function value's parameter of type `T` is now U4001.
- **References:** #354, #345.

### UNA-SA-005: in edition 0.1, a decision on `T` values given to function values

- **Severity:** Critical
- **Affected:** v0.3.0, for edition 0.1 packages; v0.1.0 to v0.1.4.
- **Fixed in:** v0.3.1; v0.1.5.
- **Summary:** a call that gave function values data decided by comparing values of `T` could reveal the decision, through the prelude's higher-order functions or a generic function of the program. Such a call now runs under the decision and raises its result.
- **References:** #346, #350.

### UNA-SA-004: in edition 0.1, a decision on `T` values through a call of a function value

- **Severity:** Critical
- **Affected:** v0.1.0 to v0.1.3.
- **Fixed in:** v0.3.0; v0.1.4.
- **Summary:** a value chosen by comparing values of `T`, passed to a function value whose result reached a sink, was accepted. It now raises the result and the program counter of the call.
- **References:** #253, #255.

### UNA-SA-003: whether `Files.write` failed revealed an internal path

- **Severity:** Critical
- **Affected:** v0.1.0 to v0.1.3; whether the v0.2.0 pre-releases were affected, `CHANGELOG.md` does not say.
- **Fixed in:** v0.3.0; v0.1.4.
- **Summary:** a host operation's failure is now labeled by the arguments that decide it, so `attempt` on a write to an `internal` path gives an `internal` `Result`.
- **References:** #310.

### UNA-SA-002: in edition 0.2, a decision on `T` values given to an effectful `uses of` parameter

- **Severity:** Critical
- **Affected:** v0.2.0-alpha.3; whether earlier pre-releases were affected, `CHANGELOG.md` does not say.
- **Fixed in:** v0.3.0.
- **Summary:** a value chosen by comparing values of `T`, passed to a `uses of` parameter whose effect revealed it, was accepted. Each caller now runs its argument under the labels of the type argument.
- **References:** #234, ADR 0067.

### UNA-SA-001: in edition 0.2, function values given for `of` parameters lost their labels

- **Severity:** Critical
- **Affected:** v0.2.0-alpha.3. The v0.1 line is not affected.
- **Fixed in:** v0.3.0.
- **Summary:** a function value given for a `uses of` or `fails of` parameter, as `map`, `filter`, `first_where` and `fold` take, lost its labels: a leak, and a false rejection.
- **References:** #210.

## Not advisories

- **#2956**, `una check` not holding an imported `main`, `init`, `step`, `on_stop` or `handle` to the run grants (v0.5.7): `una run` already refused such a package before any effect ran; the gap was in `una check` only.
- **#2461**, native code returning a value where the interpreter stops with U8001 (a narrowing conversion out of range, `/` and `mod` by zero, a `Decimal` `divide` or `remainder` by zero, a shift amount outside the width, `rescale_exact` dropping a nonzero digit; v0.5.4): each value is excluded by an `overflow` or `division` obligation or a precondition, so only a fact that nothing proved reaches one. The one such path found, the condition of `for until`, is UNA-SA-026, which lists the native divergences it gave.
- **#2472**, RUSTSEC-2026-0620, a scalar multiplication bug in the AVX-512 backend of `curve25519-dalek` before 5.1.0 (v0.5.4): the builds of `una` use stable Rust and set neither `curve25519_dalek_backend` nor `target-cpu=native`, so that backend was most likely never compiled in. That is an inference from the build settings, not a proof.
- **#2245**, the native build retagging the result of an `Int` operation that it computes without a tag test (v0.5.2; v0.2.0-alpha.3 to v0.5.1 lack it): hardening that only a wrong range fact reaches, and the range facts are refinements that verification proves. The one way to an unproven fact found since is the condition of `for until`, from v0.4.0 (#2460), fixed in v0.5.4: UNA-SA-026. The same change made on `release/v0.3` (#2470) was never released.
- **#1514 (S-41), #1515 (S-42) and #1544**, the trace of a run showing how many handler installations and operations ran under a branch on data labeled above `public` (v0.4.0): in every published release of the v0.1 and v0.3 lines and in the v0.2 alphas, in every edition they serve, this is the specified behavior. Each operation invocation appends one event, and each handler installed by `with` has the id `with:<handler>#<n>` (`spec/11 §5`); the count behind `<n>` runs across the run, by `spec/19 §7` rule 2 from release 0.2.0-alpha.3 on, and by the implementation in the v0.1 line and in releases 0.2.0-alpha.1 and 0.2.0-alpha.2. Noninterference (`spec/07 §1`) is stated per observer label. An operation of the program's effects under such a branch, directly or through a call, needs `pc ⊑ accepts` (`spec/07 §3` rule 4), so whoever sees its event already sees the branch. A `with` discharges the effects of the capability its handler serves (T-Handler, `spec/10 §6`), so an operation that handler serves is no effect of the program; from release 0.3.8 on, no observer of the formal model sees it (F1 `EvVis`). No released document or proof states that instance ids, `seq` or the number of events are independent of labeled data. "Traces never show labeled data", in ADR 0032 and in the v0.1 line's `README.md`, is about the values a trace renders (ADR 0032 rule 3), and the same `README.md` sentence says that every effect is recorded in the trace: these findings render no labeled value. An argument whose static label is above `public` is redacted (ADR 0032 rule 3), and what varies with the branch is which events occurred, how many, how they are numbered, and which `public` values their arguments carry. Outcomes that the trace wrote in clear are a separate exposure, S-45 (#1552). v0.4.0 makes it a rule, applied in every edition, that quiet code numbers no installation and appends no such event (`spec/26 §6` rule 4).
- **#773 and #775**, native code ending with an allocator abort where the interpreter reports U6003, for a wide range in a `together for` and for a copy between tasks (v0.3.15): memory stayed bounded and no label or authority guarantee was broken, so no severity of the scale applies.
- **#779**, rustls 0.23.46 for four published advisories (v0.3.15): none is reachable in the TLS configuration of `Http`.
- **#799**, the labels of some values in the Core export (v0.3.15): the export is read by the formal re-check, never by a run; no accepted program leaked through it.
- **#323**, the labels of an un-annotated `let edit` (ADR 0075): `CHANGELOG.md` names only v0.2.0 as affected, which was not published.
- **#310's `Http` part, and HTTP credentials kept to their origin** (v0.3.0): `CHANGELOG.md` names no published release that had `Http` before the fix.
- **#186**, `edit` arguments flowing back with their final labels: `CHANGELOG.md` names no affected published release.
- **#216**, defense in depth near `of` parameters: none of its sites leaked.
- **#424**, the runtime checks a task's code before calling it, and **#480**, native code aborts on a `set` outside the list: hardening that no accepted program reaches.
