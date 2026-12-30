# Known limits

This page lists what this release of Una does not do, or does only with limits, for a user who writes programs of edition `0.5`, the edition to use for new code. Each item names the rule, record or issue that states it; the [specification](../spec/) is normative, and this page only points to it.

## In short

- **Edition `0.5` is a preview.** It is the edition for new code, and a later release may still change it, with each change listed in the changelog. Editions `0.3` and `0.4` are previews too, planned to leave the compiler after they stabilize. See [Editions](#editions).
- **Proven means proven by the solver, relative to its encoding.** No certificate checks the solver's answer, and an obligation it cannot decide is an error, never a pass. See [Assurance in this release](#assurance-in-this-release).
- **The formal model covers a fragment.** No server, collection, task or deadline is proven by it: their information flow is decided by the checker's rules and tested. See [Assurance in this release](#assurance-in-this-release).
- **Much is tested, not proven:** the native executable against the interpreter, the security hunts and the timing oracles. See [Assurance in this release](#assurance-in-this-release).
- **Some numeric forms of edition `0.5` are not implemented yet,** such as a range test over a decimal and `simd required`. See [Numerics and collections](#numerics-and-collections).
- **A product of two variables is refused in a contract and unproven in code,** in editions up to `0.5`. See [Products of two variables](#products-of-two-variables).
- **Servers do not serve `https` in editions `0.4` and `0.5`,** and three of their limits have no share per peer. See [Servers](#servers).
- **A deadline cuts only three kinds of waits,** and the labels of concurrent work are coarser than the design intends. See [Tasks and timing](#tasks-and-timing).
- **A contract cannot read a field of a variant,** and `when` is not in the refinement language, in editions up to `0.5`. See [Reading a variant's field in a contract](#reading-a-variants-field-in-a-contract).
- **This release runs on macOS on arm64 only.** Linux is not a shipped target from 0.5.7: on Linux with glibc 2.28 or later, on arm64 and x86-64, and on Windows through WSL 2, the last release is 0.5.6, with no later fix, security fixes included, until a Linux target returns. See [Platforms](#platforms).

## Editions

Each package names its edition in `ita.una` ([`spec/13 §7`](../spec/13-diagnostics-and-abi.md), [`spec/30`](../spec/30-packages.md)). `una --version` lists the editions a release serves and which of them are previews.

- **Write new code in edition `0.5`.** It has every construct of edition `0.4`, and adds the collections of [`spec/28`](../spec/28-collections.md), the numerics of [`spec/29`](../spec/29-numerics.md) §16 to §19 and the binding words `const` and `var` (ADR 0137, ADR 0139 rules 6 and 7). Collections and these numerics exist only in edition `0.5`: in a package of edition `0.4`, `import std.collections` is U1001, with advice that names edition `0.5` (`spec/13 §7`).
- **Edition `0.5` is a preview.** It stays one until the rules that target it have landed and a release makes it stable (`spec/13 §7`, ADR 0139 amendment of 2026-11-20). Until then, a later release may accept a construct that earlier releases reject, add obligations, errors and keywords, and change or remove a construct of the edition (ADR 0121 rule 3). A program that one release accepts gives the same result in a later release, or is rejected with a diagnostic, except for a fix of a soundness or security error and a change at a point that the construct's record declares unsettled (ADR 0121 rule 4). Each release that changes the edition lists the changes under the heading "Edition `0.5` preview: changes that may need edits" in its changelog (ADR 0121 rule 6).
- **Editions `0.3` and `0.4` are previews with a short life.** They are served beside `0.5` for the packages already written in them, and are not meant for new code. The compiler serves at most two editions in the long run (ADR 0139 rule 4), so editions `0.3` and `0.4` are planned to stabilize with `0.5` and then to retire, by a plan of their own as ADR 0140 is for editions `0.1` and `0.2`. Move a package to `0.5` now. A package of edition `0.4` moves by changing its `edition` line to `0.5` and running `una fix`, which rewrites each `let` to `const` or `var` (U7007, `spec/13 §7`). A package of edition `0.3`, with a `una.toml`, first runs `una migrate`, which writes `ita.una` and `ita.lock` for edition `0.4` (`spec/30 §8`).
- **Editions `0.1` and `0.2` are stable and are being retired.** From the release that ADR 0140 rule 1 names, no release serves them, and their users move to an edition the compiler serves (ADR 0140 rule 3).
- **Some guarantees differ by edition.** A `Clock` reading carries the timing label of the code before it from edition `0.4` (issue #898, ADR 0116 amendment of 2026-11-09); in editions `0.1` to `0.3` it is an unlabeled `Int` ([`spec/14 §3`](../spec/14-standard-library.md)), so a program with a `clock` grant there can turn elapsed time into a public value. A `Json` value of edition `0.4` or later has one label, the join of what entered it, so a `public` field beside a `secret` one reads as `secret`; in editions `0.2` and `0.3` its positions are `public`, and a labeled value given to a constructor is U4001 ([`spec/23 §5`](../spec/23-json.md) rule 2, #917).

## Assurance in this release

A guarantee of this release is proven, tested, trusted, assumed or human-reviewed, and these are not the same. `una report` lists the zones of a build ([README](../../README.md#what-una-proves-trusts-and-assumes)), and the [trusted computing base](../security/tcb.md) says, for each component, what a bug in it can cause and what guards it.

- **Proven means discharged by the checker and the solver.** The checker decides types, labels, information flow and capabilities by its rules, and the verifier encodes each contract, refinement and overflow obligation as an SMT-LIB query (`spec/12 §4`) for Z3, the solver built into `una` (ADR 0124). An obligation is proven when Z3 answers `unsat`. That proof is relative to the encoding and to the solver: no certificate checks an `unsat` answer, and the encoding is not modeled ([TCB §3.2](../security/tcb.md#32-the-verifier-and-the-solver)).
- **`unknown` is an error.** An obligation the solver cannot decide within its step budget or its wall-clock guard is U5002, an error like a refuted one (U5001). Una asks the solver for a proof and never takes a timeout for one (charter P8). A crash or a limit of the solver process is `unknown` too, never a proof, and it is never cached.
- **The formal re-check covers a fragment, and fails closed.** The Lean development in `formal/` proves type safety and noninterference for fragment F1, and a checker proven sound in Lean re-checks the Core that `una core --json` exports, declaration by declaration ([TCB §3.1](../security/tcb.md#31-the-checker), `docs/plan/formal-track-status.md`). It runs in the release gates: `formal` builds the proofs and replays past findings, and `hunt` re-checks the security hunt's 6,888 generated programs ([release gates](../release-gates.md)). Its coverage of the conformance cases and the examples was last measured by hand, on 2026-11-06, with no committed script, and no gate repeats it. `una check` does not run it on your package. A form outside F1 gives "not re-checked", never "accepted". Outside F1 are, among others: HTTP servers, refused by name (ADR 0123); the collections of `std.collections` and a `checked` of a collection (ADR 0119); `tasks` statements, `start` and `first of`; `for ever within`, whose deadline is timing; refinements, `together`, maps, JSON and `Http`. So no server and no collection is proven by the formal model: their information flow is decided by the checker's rules and tested.
- **Tested, not proven.** The conformance suite, the unit and scaling tests, and the comparison of the native executable with the interpreter on the runnable programs of the suite and the examples are tests. That an executable of `una build` gives the interpreter's output, failures and trace is tested, not proven; with tasks on the real clock the order of the effects of different tasks may differ, and `--virtual-time` makes the executable follow the interpreter's schedule (`spec/27 §8` rules 3 and 4).
- **The security hunt does not generate edition `0.5` programs.** The hunt (`scripts/security-hunt`) generates programs and compares them with the rules and with the formal re-check: it searches for defects and cannot show that there are none. Its fixed run in the release gate `hunt` writes programs of editions `0.1` to `0.4` only (`DEFAULT_EDITIONS` and `OPERATOR_EDITIONS` in `scripts/security-hunt/hunt/families/__init__.py`). Its server run (#1011: malformed requests, replies with injected headers, and the two-run oracle over servers whose handlers read labeled data) needs a test build of `una`, runs at release validation or overnight, and is not a gate of its own ([release gates](../release-gates.md)).
- **The timing oracles are statistical.** The timing channels of tasks, deadlines and servers are guarded first by the checker's labels (U4001, U4003) and by deterministic tests, such as the scheduler's test in `crates/una-rt/src/sched.rs`. On top of them, most timing oracles run, on the real clock, programs that differ only in `secret` input, 20 runs of each, and compare their times with a rank test or their outcomes run by run; positive controls vary a `public` input instead, so that the channel must show (`crates/una-cli/tests/timing_channels.rs`, `spec/31 §6`). The oracles run in the release gates (`timing-channels`, and the timing step of `mac` and `linux-arm64`), not on each change. A pass is evidence that the channel did not show at that sample size on that machine, not a proof that it is closed. Timing stays outside the verification model, as every report says.
- **Trusted and assumed.** The toolchain itself, the solver, the standard library, the host capabilities, the TLS stack, `trusted` modules and the key of the proof cache are trusted. The behavior of external systems beyond their declared signatures is assumed, and so is the secrecy of the key under which a server places its connections, with SipHash-2-4 as a pseudorandom function (`spec/31 §6`).
- **Human-reviewed.** A change to the soundness rules, the information-flow rules, the verifier's encoding or the trusted base, and a security fix, gets an adversarial review separate from its author before it merges. That requirements and contracts state the intent is for their authors and reviewers to judge.

## Numerics and collections

These limits are those of [`spec/28`](../spec/28-collections.md) and [`spec/29`](../spec/29-numerics.md), in edition `0.5`.

- **No range test over a decimal.** `x in 0.00..1.00` over a `Decimal[s]` is U2001; write the test with `<=` and `>=`. Range sugar on the type, `Decimal[2] in 0.00..100.00`, is accepted (`spec/29` §16 rules 14 and 17).
- **Steps not landed yet.** `spec/29` lists, in each section, what is still refused until a later step: `simd required` and the `F32` and complex element types of dense values (§17, "What has landed"); and complex elements of dense values (§19 rule 10).
- **A list inside a `Map` value or a `List` element is copied by `append`.** The container still holds the list when `append` runs, so n appends to such lists that grow to O(n) items cost O(n²), with `get` and `set` and with `update` alike. Build each list in a `var` of its own and store it once, as the collections page shows. In-place update is tracked in [una#3063](https://github.com/una-lang/una/issues/3063) and is not shipped.
- **Few methods in contracts.** In a contract, a `where` clause or a predicate, a `HashMap` or a `HashSet` offers only `.len` and `has`: its other methods there are U2014 (`spec/28 §7` rule 8).

### Products of two variables

In editions up to `0.5`, the solver treats the product of two values that are not literals as an unknown function: it knows that the product of two non-negative values is non-negative, and nothing else, no upper bound included (`spec/12 §2`, ADR 0033 rule 5). Two things follow.

- **In a clause, `a * b` of two non-literals is U2014.** A `where`, `requires` or `ensures` admits `*` only where at least one operand is a literal (`spec/03 §3`). A module constant of edition `0.5` counts as a literal there since v0.5.5 (#2581).
- **In code, the `overflow` obligation of such a product on a fixed-width type is U5002.** The product has no upper bound for the solver, so the obligation is `unknown`, and `unknown` is an error, even when the declared ranges of the factors keep the product within the type (`spec/18 §3` rule 1).

A covenant that compares a holder's assets with a floor in basis points, where the floor is an input, meets both:

```una
-- edition 0.5
-- fails with U2014
module covenant

pub kind Bps = I64 in 0..10000

pub kind Cents = I64 in 0..900000000000000

--- Whether `held` covers `floor` basis points of `net`.
pub covered(floor: Bps, net: Cents, held: Cents) -> Bool
  requires held * 10000 >= floor * net
=
  true
```

```una
-- edition 0.5
-- fails with U5002
module covenant

pub kind Bps = I64 in 0..10000

pub kind Cents = I64 in 0..900000000000000

--- The product of the floor and the net assets, before it is scaled down by 10000.
pub required(floor: Bps, net: Cents) -> I64 = floor * net
```

The workaround is to make one factor a module constant, which is a literal in a contract and in code, so the product is linear and its `overflow` obligation is proven from the range of the other factor:

```una
-- edition 0.5
module covenant

pub kind Cents = I64 in 0..900000000000000

--- The floor of the covenant, in basis points of the net assets.
const floor_bps: I64 = 2500

--- Whether `held` covers the floor of the covenant.
pub covered(net: Cents, held: Cents) -> Bool
  ensures result == (held * 10000 >= floor_bps * net)
=
  held * 10000 >= floor_bps * net
```

When the floor is an input, the other workaround is a guard in code that bounds the product before it is computed. Edition `0.6` is planned to admit the product of two variables in a contract and to bound it from the factors' declared types; until it lands and a release serves it, the limit above holds in every edition that this release serves.

## Servers

These limits are those of [`spec/31`](../spec/31-http-servers.md), HTTP servers through the capability `HttpServer`. The guide [Serving HTTP](serving-http.md) teaches it.

- **No `https` in editions `0.4` and `0.5`.** The TLS server, and the check that the key matches the certificate, are edition `0.6` (ADR 0123, amendment of 2026-12-20), and wait for the decision on the project's TLS provider (#1059). In editions `0.4` and `0.5`, a run with an `https` grant checks its key and certificate files and binds; if its program serves, it then stops before `main` with a usage error, exit code 2, and otherwise it closes its listeners before `main`. It never serves plain bytes on that address (`spec/31 §2` rule 8, `§6` rule 10). For TLS, put a proxy in front of a plain `serve:http://` grant.
- **Scripted connections do not run.** `una run` and executables take `--serve-script` and `--serve-out`, but a script that is read and checked ends the run with the usage error "the scripted connections of `--serve-script` do not run in this release yet". Only the toolchain's own test builds serve a script (`spec/31 §8` rule 6).
- **A `within` in a `serve` section does not run in editions `0.4` and `0.5`.** It is edition `0.6` (ADR 0123, amendment of 2026-12-20). `una check` accepts it, but `una run` and `una build` stop with a usage error ("the `within` of the `serve` section of module ... does not run in editions 0.4 and 0.5 (ADR 0123, amendment of 2026-12-20)").
- **Coarse timing label of a server.** The label `L_srv` of the serve threads joins the timing label of every `within`, `first of` and `for ever within` of a package that performs an operation of `HttpServer`. It is `internal` in a server whose request tasks, and the code after its server operations, work on `public` and `internal` data, so a `start ... within` is accepted there; any work on `secret` data in that code makes it `secret`. The code that can run after a server operation is taken coarsely, as the bodies of every caller of the function that performs it (`spec/31 §1` rule 5 item 7). The specification lets this label become more precise in a later release, and not stricter.
- **No share per peer for three limits.** A grant's `waiting`, `/once` and `delivered` have no share per peer: at the defaults, about 16 well-behaved addresses can fill `waiting` (ADR 0123, amendment of 2026-11-02, decisions of the implementation, item 5; `spec/31 §2` rule 2). A request read in full when `waiting` is full is answered `503` with `Retry-After: 1` (`spec/31 §6` rule 5). The limits that do have shares make an exhaustion cost many addresses, not one, and do not remove it; an operator facing it raises the grant's limits or puts a filter in front (ADR 0123 rule 7).
- **A listener the program never serves.** A package that has a `serve:` grant, never uses `HttpServer` and has no `serve` section still binds its listener before `main`, silently and on any granted address, `0.0.0.0` included: the system completes the connection handshakes, nothing answers, and no `serving on` line is written ([Serving HTTP](serving-http.md), `spec/31 §6` rule 14). Read a package's `run grants`, or its report, before running it.
- **No fuzz target for the HTTP parsers.** The request reader of the serve engine, the response parser of `Http` and the chunked decoder have no fuzz target: they are tested, not fuzzed (#1883).
- **No memory-model test of the serve threads.** Their sleep and wake protocol has no memory-model test with `loom`, and a grant's worst-case memory does not count the `rustls` buffer limits of serving connections.

## Tasks and timing

These limits are those of [`spec/26`](../spec/26-long-running-programs.md) and [`spec/27`](../spec/27-tasks-and-time.md). The guide [Tasks and time](tasks-and-time.md) teaches the constructs they concern.

- **A deadline cuts only three kinds of waits.** A deadline interrupts exactly the operations of `Http`, `acquire` of `std.limit`'s `Limit` and `next` of `HttpServer`, the closed list of `spec/26 §7` rule 3: each waits no longer than the earliest deadline that covers it and fails with its time-out failure, `HttpError.TimedOut`, `Limited.RateLimited` or `ServeError.TimedOut` (`spec/27 §5` rule 6). Other code inside `e within d` is canceled at its next check point, after an operation in progress completes (`spec/27 §5` rule 5). A request sent before its deadline passed stays sent, so an interrupted request is an effect in doubt (`spec/27 §5` rule 6).
- **A cut operation whose failure is less secret than the deadline is refused.** Whether an operation completes or times out depends on how long the code before it took. So when a `for ever within` body can perform an operation of that list whose declared failure label is below the body's timing label, the package is U4001 at the loop (`spec/26 §7` rule 5, #2866). In a server package this refuses code that can reach `next` under a deadline: `next` fails `public`, below the `internal` that `L_srv` gives every deadline there.
- **The residue label `L_res`.** In a program whose started tasks or races make requests, every `within` is at least `internal` (`spec/27 §5` rule 8). The failure of a `within` carries that label, and `if error pass` and `if error fail` on it are U4002 when it is above `public`. `L_res` also joins the label of every `first of`, every `for ever within`, every tick, the limits of grants and the statement an installation of `limiter` scopes over (`spec/26 §7` rule 5, item 6). A program pays for it only when its started tasks or its races make requests. The code that runs between such a request and a later time limit counts too, since it decides whether the request is still running there: work on `secret` data between the two makes the outcome of the time limit `secret`. Do that work before the request or after the last time limit. In a loop everything comes between, so there such work, such a request and a time limit whose outcome must stay `internal` do not go together.
- **A time limit inside a policy.** A `within` or a `first of` in the `via` of a policy decides the policy's result, and no label is checked there. So it is refused (U4001) when something that is not the policy's own can decide it: a race or a `tasks` statement that made a request before the policy was called, even with `public` data only, since the network decides how long a request runs and that is `internal`; another policy inside the time limit that can hold data above `public`; or a function of another module on data above the policy's `from` (`spec/07 §5` rule 7). Call the policy before the request, or set the time limit in the code that calls the policy, where its outcome has its label.
- **Code the checker does not see.** `L_res` is the top label when the package's code can reach a function of a standard module whose body holds a `tasks` statement or a `first of`, or a function of a dependency whose code the checker does not see, until issue #1166 makes these precise (`spec/26 §7` rule 5, item 6).
- **Concurrent work in a lambda or a handler's operation.** A request in a lambda's body, and a server operation in a lambda's body or in a handler's operation, count the work beside them as the top label, since their callers are not one function's (`spec/27 §9` rule 5, `spec/31 §1` rule 5 item 7, #1154). A request in a handler's operation is labeled by the functions that install the handler and those that perform its operations, and by the work beside them (#2541).
- **Grants with limits.** When a grant of `run grants` carries limits, `una check` reports U4001 at each `Http` site whose own label is above `internal`, and `una run` and the executable refuse a `--grant` with limits when the label of the program's requests is above `internal`, a usage error, exit code 2, before `main` starts (`spec/27 §9` rule 5). In a run where a grant carries limits, a request never parks on the reactor: it runs on a helper of the I/O pool and holds its slots until the helper returns (`spec/27 §9` rule 3).
- **Tasks started in quiet code wait for their statement's task.** In the interpreter and under `--virtual-time`, a task started under a raised program counter is held by its `tasks` statement and runs on the turn of the task that runs the statement (#1545, `spec/27 §7` rule 4). A held task that runs longer than a turn, or that waits itself, takes turns of its own, which can still move the order of other tasks' events by how much work it did (#1708). The work of a policy call does not: the call is one step of the schedule, but for the 10 milliseconds of a turn in a run that serves live peers (`spec/27 §8` rule 2).
- **The depth of a started task can show `internal` data.** A started task that runs past `--task-depth`, or short of its stack, ends alone and the run goes on (`spec/27 §7` rule 4). When `internal` data decide how deep it goes, as the length of a request's body can, what follows the abort follows that data too (#1677). For its later effects there is the depth floor: after a call whose depth is labeled `internal`, a `public` effect of the task is U4002, while a `reply`, an `Http` request and a `Files` write stay legal (`spec/27 §8` rule 5). When such a call stands in the block of a `tasks` statement that a started task runs, outside every started expression, every `start` of that statement runs under the same floor, those written before the call included. Above `internal`, a call that the task makes with no fixed bound on its depth is refused with U4002 when such data may decide that depth (`spec/27 §8` rule 5). A task that ends alone in a call made under a program counter above `public`, the depth floor included, writes no `aborted` event in the trace and no line on standard error, and neither does a task started in such a call or under such a floor (ADR 0117 amendments of 2026-12-11, D, and of 2026-12-24). A started task whose depth floor after its `start` is labeled above `public` writes no events to the trace at all, and nor do the tasks of the blocks it runs or the tasks it starts; `una report` names each such `start` (`spec/27 §7` rule 4). `una run` and the executable refuse a `--task-depth` below the longest chain of calls a started task's code shows (C, #1681), and a `--max-depth` below the longest such chain counted from the start of the run (`spec/27 §3`). The order of other tasks' effects can still follow the data, since the task frees its place under `at most n at once` (#1708), and so can how far a canceled task got. A server starts one task per request. For a task that holds a reply right, IF6 also applies to the status code that its peer reads, which may carry `internal` data as a reply may (`spec/31 §1`). The report's `information.timing` has the `task switch` entries (`spec/13 §6`).
- **Coarser labels and missing measurements.** The labels of concurrent work are less precise than the design intends: `L_res` where the reactor removes the residue, the code after a server's hand-offs in `L_srv`, and the task-switch rule. Structural placement on nested constructs is not measured, nor whether a rare 100 ms stall can happen without load.

## Reading a variant's field in a contract

In editions up to `0.5`, a contract reaches the fields of a record, and tests a sum with `is Variant`, without binding the payload; it cannot read a field of one variant of a sum (`spec/03 §3`, `spec/02 §6`). Two limits follow.

- **`result.shortfall` is U1001.** A sum has no field of that name; only a pattern reaches the fields of its variants. The message says that the kind has no such field.
- **`when` is not in the refinement language.** The body of a `predicate reflect` must be in it, so a `when` that matches a variant and reads its payload there is U2015 (`spec/03 §4`).

A verdict of a covenant check has two variants, and the property that a shortfall is positive cannot be stated on the verdict:

```una
-- edition 0.5
-- fails with U1001
module covenant

pub kind Cents = Int in 0..900000000000000

pub kind Verdict = Meets(headroom: Cents) | BelowFloor(shortfall: Cents)

--- The verdict on `held` assets against a `net` obligation.
pub assess(net: Cents, held: Cents) -> Verdict
  ensures result is BelowFloor implies result.shortfall > 0
=
  if held >= net
    Meets(headroom: held - net)
  else
    BelowFloor(shortfall: net - held)
```

```una
-- edition 0.5
-- fails with U2015
module covenant

pub kind Cents = Int in 0..900000000000000

pub kind Verdict = Meets(headroom: Cents) | BelowFloor(shortfall: Cents)

pub predicate reflect short(v: Verdict) -> Bool =
  when v
    is BelowFloor(shortfall) -> shortfall > 0
    else -> false
```

The workaround, in editions up to `0.5`, is to state the property on the producer of the payload: a contract on the function that builds the variant, over the arguments it builds it from, which the verifier proves where the variant is made.

```una
-- edition 0.5
module covenant

pub kind Cents = Int in 0..900000000000000

pub kind Verdict = Meets(headroom: Cents) | BelowFloor(shortfall: Cents)

--- The verdict of a held amount that falls `gap` short of the obligation.
pub below_floor(gap: Cents) -> Verdict
  requires gap > 0
  ensures result is BelowFloor
=
  BelowFloor(shortfall: gap)
```

A caller reads the property from the contract of the producer, not from the verdict it holds. Edition `0.6`, in development, admits a `when` over a sum kind in a `reflect` predicate, so a predicate states the link between a variant and its payload, and a contract calls it ([`predicate`](language/types/predicate.md#a-property-of-a-variants-fields)). Inside such a predicate, the solver does not know the declared range of a field: a proof that needs it reads the field in code. Where U5001 shows a value outside that range, or a variant that a predicate reaches through another predicate, state the range in the predicate or the contract, and call the inner predicate in the contract itself.

## Platforms

- **Where Una runs.** This release ships for macOS on arm64 (`aarch64-apple-darwin`) only, the list in `scripts/release-targets.txt`. Linux is not a shipped target from 0.5.7 (ADR 0124's amendment of 2026-12-17): the last release for Linux on arm64 and x86-64 (`aarch64-unknown-linux-gnu`, `x86_64-unknown-linux-gnu`) is 0.5.6, and on Linux the installer refuses a later version before any download with "Linux is not a shipped target from v0.5.7; the last Linux release is v0.5.6: run the installer with UNA_VERSION=0.5.6". Linux users get no later release, and so no later fix, security fixes included, until a Linux target returns. Windows is not supported natively (ADR 0143 plans a target); the route through WSL 2 with Ubuntu 24.04 uses the Linux archive ([Getting started](getting-started.md#windows-through-wsl-2)), so it ends at 0.5.6 too. The Linux notes below describe 0.5.6 and earlier. The installer stops with "no Una release for" any other platform (`install.sh`).
- **glibc 2.28 or later on Linux.** The Linux `una` is a dynamic executable against the system's glibc, built on AlmaLinux 8, glibc 2.28 (ADR 0124 rule 1, #2105). It is tested on Ubuntu 22.04, Debian 12 and AlmaLinux 8, and inferred from the symbol versions it needs to run on Ubuntu 20.04, Debian 10 and 11, and RHEL 8 and later and its rebuilds. It does not run on musl systems such as Alpine. `scripts/check-release.sh` refuses an archive whose `una`, or an executable it builds, asks for a later glibc symbol version. The C++ runtime of the solver is linked into `una` statically; beside glibc it loads only GCC's unwinder `libgcc_s.so.1`, as every Rust program for Linux on glibc does.
- **`una build` on Linux needs `cc`.** On macOS, `una build` links with the linker built into `una` and runs no other program (ADR 0124 step 3). On Linux, `una check`, `una test` and `una run` need no other program, but `una build` links through a C compiler available as `cc` (gcc or clang, with the C library's development files); without it, it stops with "cannot run the system linker `cc`" ([`spec/16 §1`](../spec/16-native-backend.md)). The executable it writes is dynamic against the glibc of the machine that built it, and runs on the same or a newer glibc only; no static or musl executable is written until `una`'s own ELF linker is finished (ADR 0124 step 4).
- **A macOS archive downloaded in a browser.** The macOS `una` is ad hoc signed and is not notarized. An archive downloaded in a browser carries the `com.apple.quarantine` attribute, and so do the files unpacked from it: macOS kills that `una` when it starts (exit code 137), and `una` prints nothing. Use the installer, or remove the attribute from the unpacked `una` with `xattr -d com.apple.quarantine <file>` ([Getting started](getting-started.md#an-archive-downloaded-by-hand-on-macos)).
- **Not as root.** The solver refuses to run as root, whose privileges no confinement removes: `una check` run as root fails with U5003, "the solver could not be confined: the solver must not run as root" (ADR 0124 rule 7). Run `una` as an ordinary user, in a container too (`docker run --user 1000:1000 ...`).
- **The solver's confinement on Linux.** The solver child confines itself with a seccomp filter before it reads the query. The filter refuses `open`, `openat` and `openat2` with `EACCES`, so that glibc, which reads the processor count again during a query, takes its fallback; `O_CREAT` is refused the same way. It kills the child at once on the dangerous calls: sockets, starting a program or another process (`execve`, `execveat`, a `clone` that does not start a thread, and on x86-64 `fork` and `vfork`), `ptrace` and reading or writing another process's memory, a signal to another process, executable memory, and on x86-64 `creat`; that ends the proof as U5003, never as a pass. Every other call it does not allow, such as `mkdirat` or `renameat`, fails with `ENOSYS` without running, and the solver goes on. Either way the child opens and creates no file (ADR 0124 rule 7, [trusted computing base](../security/tcb.md)).
- **A deep program needs a large stack reservation.** `una` runs each command, and its checker, on threads of 1,088 MiB of reserved stack each, sized from the depth bound of Core IR, 131,072 levels ([`spec/02 §9`](../spec/02-grammar.md)). The reservation is address space, not memory: a thread commits only the pages it touches. A limit on virtual memory (`ulimit -v`) below about 2.5 GiB, or strict overcommit (`vm.overcommit_memory=2`), can refuse it. `una` then writes one note to stderr, `note: the system refused a thread stack of 1088 MiB ...` (none under `--json`), and runs the command on a smaller stack, where a program nested near the bound can abort with a stack overflow. Programs far below the bound are not affected (#2357).
- **No message when every descriptor is already open.** A process started with every descriptor under its soft limit of open files (`ulimit -n`) open, `una` or an executable, ends before any of its code runs: the system's dynamic loader cannot open the shared libraries. On macOS the process ends with SIGABRT and prints nothing (exit status 134); on Linux the loader prints `error while loading shared libraries: ... Error 24` and exits with 127. With one descriptor free, `una` and executables run, and a program that handles stops reports a usage error that names the limit ([`spec/13 §5`](../spec/13-diagnostics-and-abi.md), #1765).
- **Foreign code inside `una`.** The `una` binary holds code not written in Rust: the Z3 solver, a C++ library (ADR 0124), which uses the system's C++ runtime on macOS (`/usr/lib/libc++.1.dylib`) and, on Linux, the GNU C++ runtime (`libstdc++`) linked into `una`, and the C and assembly of `ring`, the cryptography of the default TLS provider (ADR 0133 rule 17), which the runtime that `una build` links holds too. The [foreign code inventory](../foreign-code-inventory.md) lists each item, where it reaches and its plan.
- **Earlier releases.** The installer refuses a `UNA_VERSION` before 0.4.0, which needs a separate Z3 it no longer installs; on Linux a release after 0.5.6; Linux on x86-64 for a release before 0.5.3; and, on a glibc older than 2.39, the releases 0.4.0 to 0.5.1, which were built on Ubuntu 24.04 (`install.sh`). As root it also refuses a `UNA_HOME` or `TMPDIR` that a user other than root could change, judged by owners and mode bits only.
