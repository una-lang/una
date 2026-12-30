# Tasks and time

This page shows how a Una program does several pieces of work at once and how it puts a time limit on work: `together`, the `tasks` statement and `start`, `within`, `first of`, and the `limiter` of `std.limit`, which paces work to a rate. It covers what each construct does, why it exists, its forms, what cancellation does to a task, how the two engines schedule tasks, and the programs the checker refuses, with the reason for each. The specification is normative: [`spec/19`](../spec/19-structured-concurrency.md) for `together` and [`spec/27`](../spec/27-tasks-and-time.md) for the rest, with [`spec/26 §7`](../spec/26-long-running-programs.md) for `for ever within`; this page only points to it. Each code block on this page is checked by the tests, and each block that shows an output is that command's output.

`together` exists from edition `0.2`. `tasks`, `start`, `within`, `first of` and `std.limit` exist from edition `0.4`, which a package names in `ita.una` and which is a preview ([`spec/13 §7`](../spec/13-diagnostics-and-abi.md), [Known limits](known-limits.md)). The packages and blocks below are of edition `0.5`, which has every construct of edition `0.4` and writes its bindings `const` and `var` where edition `0.4` writes `let` and `let edit`.

## Words used on this page

- A **task** is a piece of work that may run at the same time as other work of the same program. `together`, `start` and `first of` start tasks, and none of them lets a task outlive the code that started it: a block that starts tasks ends only once they have all ended (`spec/19 §1`, `spec/27 §7` rule 4).
- A **deadline** is a moment after which the program stops waiting for a piece of work. `within` sets one; its length is a number of milliseconds (`spec/27 §5` rule 2).
- **Canceling** a task asks it to stop. The task is never stopped in the middle of a step: it stops at its next **check point**, which is each call, each operation and each loop iteration (`spec/19 §6` rule 4, `spec/27 §5` rule 5).
- An **operation** is a call of a capability, such as `@console.print`. Its effects are what the program does outside itself, and the **trace** is the record of them (`spec/11 §5`).

## Work side by side: `together`

`together` runs two or more `const` branches as tasks and waits for all of them; `together for` runs one task per element of a list. A task cannot change a binding declared outside it: it returns its result instead. The [`together` page](language/control-flow/together.md) has its forms, edge cases and diagnostics.

`ita.una`
```text
ita stock
  version 0.1.0
  edition 0.5

run
  entry stock
  grants
    console
```

`src/stock.una`
```una
module stock

count(shelf: Int) -> Int = shelf * 3

pub main() -> Unit
  uses @console: Console[print]
=
  together
    const east = count(4)
    const west = count(5)
  const shelves = together for shelf in [1, 2, 3]
    count(shelf)
  @console.print("east {east}, west {west}, shelves {shelves}")
```

```text una="run ."
east 12, west 15, shelves [3, 6, 9]
```

The result is the same as running the branches one after another, in order. Use `together` when the program needs every result before it goes on.

## Starting tasks: `tasks` and `start`

`start` starts a task and goes on at once, without waiting for it. Every `start` stands in the block of a `tasks` statement, and the statement ends only when its block has ended and every task it started has ended (`spec/27 §7` rules 2 and 4). `tasks at most n at once` bounds how many of its tasks run at the same time: a `start` that would pass the bound waits until one of them ends. Without the bound, it is `max(64, M)`, with `M` the run's `--max-memory` in MiB (`spec/27 §7` rule 2).

Use `tasks` when the number of tasks is known only while the program runs, such as one per order or one per request, and when no code needs their results.

`ita.una`
```text
ita orders
  version 0.1.0
  edition 0.5

run
  entry orders
  grants
    console
```

`src/orders.una`
```una
module orders

send(order: Int) -> Unit
  uses @console: Console[print]
=
  @console.print("order {order} sent")

pub main() -> Unit
  uses @console: Console[print]
=
  tasks at most 2 at once
    for order in 1..4
      start send(order)
  @console.print("every order sent")
```

```text una="run --virtual-time ."
order 1 sent
order 2 sent
order 3 sent
order 4 sent
every order sent
```

The last line comes after the others because the `tasks` statement waits for its four tasks. `una run .` prints the same lines. The executable of `una build .`, run on the real clock, runs started tasks on several threads, the workers, so its first lines may come in another order, such as `order 2 sent` before `order 1 sent`; `--virtual-time` makes it follow the interpreter's order (`spec/27 §8` rules 3 and 4).

A started task has no value and no failure that code could receive, so the checker asks for these:

- **It must not fail.** A started call that can fail needs `if error use` or `attempt`; `if error pass` and `if error fail` are refused too (U3029, `spec/27 §7` rule 2).
- **Its type is `Unit`.** `start total(order)`, where `total` returns an `Int`, is U2011.
- **It stands in a `tasks` block.** A `start` outside one, or inside a task of `together` or `first of`, or in a lambda, is U2035 (`spec/27 §7` rule 2).
- **It takes no `with` clause** (U2035), and it cannot assign or `edit` a binding declared outside it (U2023), as a `together` branch cannot.

```una
-- edition 0.5
-- fails with U3029
module orders

pub kind SendError = Offline | Refused

send(order: Int) -> Unit
  fails SendError
=
  if order < 0 then fail Offline else unit

pub send_all(orders: List[Int]) -> Unit
=
  tasks
    for order in orders
      start send(order)
```

```text una="check ."
[U3029] Error: `send` can fail, and a started task must not fail, since no code receives its failure; handle it with `if error use`, or wrap the call in `attempt`
...
```

Handled with `if error use`, the call is accepted:

```una
-- edition 0.5
module orders

pub kind SendError = Offline | Refused

send(order: Int) -> Unit
  fails SendError
=
  if order < 0 then fail Offline else unit

skipped(order: Int) -> Unit = unit

pub send_all(orders: List[Int]) -> Unit
=
  tasks
    for order in orders
      start send(order)
        if error use skipped(order)
```

A started task whose call depth can depend on data above `public`, such as a recursion over an `internal` list, writes no events to the trace, and neither does a task started in the same `tasks` block as such a call; `una report` names each such `start` with a line `no trace events` (`spec/27 §7` rule 4).

## A time limit: `within`

`e within d` gives `e` at most `d` to finish (`spec/27 §5`). It stands after the expression of a statement or a binding, or after `attempt`:

```una
-- edition 0.5
module prices

import std.time (millisecond, second)

lookup(sku: Int) -> Int = sku * 10

pub price(sku: Int) -> Int
=
  const found = lookup(sku) within 2 * second
    if error use 0
  found

pub price_or_none(sku: Int) -> Int
=
  const found = attempt lookup(sku) within 500 * millisecond
  when found
    is Ok(value) -> value
    is Err(failure) -> -1
```

**The deadline is a number of milliseconds.** `d` is an `Int of Millisecond` (a unit of measure, [`spec/25`](../spec/25-units-of-measure.md)), and `std.time` gives the constants `millisecond`, `second` and `minute`, which are 1, 1000 and 60000 milliseconds (`spec/26 §2` rule 2). A plain number, or a value in seconds, is U2028:

```una
-- edition 0.5
-- fails with U2028
module prices

lookup(sku: Int) -> Int = sku * 10

pub price(sku: Int) -> Int
=
  const found = lookup(sku) within 2000
    if error use 0
  found
```

```text una="check ."
[U2028] Error: the deadline of `within` is an `Int of Millisecond` from `std.time`, found `Int`
...
   │ Help: repair 1: write the deadline in milliseconds, as `100 * millisecond` with `import std.time (millisecond)`
...
```

A deadline must be at least one millisecond: `within 0 * millisecond` is U5001, a proof obligation the verifier refutes (`spec/27 §5` rule 2).

**A `within` can always fail,** so it needs an `if error` clause or `attempt` (U3007, `spec/27 §5` rule 4). When `e` cannot fail, the failure is `Expired`, of the kind `Deadline` of `std.time`. When `e` can fail with a kind `E`, the failure is `Timed[E]`: `TimedOut` when the deadline passed, `Failed(error: x)` when `e` failed with `x` in time (`spec/27 §5` rule 3). `if error pass` passes the failure on when the function's error kind has a variant `TimedOut` without fields:

```una
-- edition 0.5
module routes

import std.time (millisecond)

pub kind RouteError = NoPath | TimedOut

shortest(stops: Int) -> Int
  fails RouteError
=
  if stops < 0 then fail NoPath else stops * 2

pub plan(stops: Int) -> Int
  fails RouteError
=
  const route = shortest(stops) within 50 * millisecond
    if error pass
  route
```

**What happens at the deadline.** When the deadline passes, `e` is canceled at its next check point. An operation in progress completes first; nothing after it runs. The result is the time-out even when `e` returns at its deadline or after it, and its value is dropped (`spec/27 §5` rule 5). Effects already performed stay. In this edition a deadline cuts the wait of three operations only, the interruptible ones (`spec/26 §7` rule 3): every operation of `Http`, which fails with `HttpError.TimedOut` at the deadline, and what it sent before stays sent; `acquire` of `std.limit`, which fails with `RateLimited` (see [Taking turns](#taking-turns-limiter)); and `next` of `HttpServer` ([Serving HTTP](serving-http.md)) (`spec/27 §5` rule 6).

A test shows a time-out without waiting: tests run on a virtual clock, which only the program's own waits move, and `elapse` of `std.testing` moves it forward at once (`spec/26 §8`). This handler takes `delay` to answer:

```una
-- edition 0.5
module quotes

import std.testing (elapse)
import std.time (Millisecond, millisecond)

pub capability Quotes
  op price(item: Text) -> Int

--- A duration of at least zero.
pub kind Delay = Int of Millisecond where it >= 0

--- A source of quotes that takes `delay` to answer.
pub handler slow_quotes(delay: Delay, answer: Int) for Quotes
  op price(item) =
    elapse(delay)
    answer

--- The price of `item`, or `fallback` when no quote arrives within 100 ms.
pub price_or(item: Text, fallback: Int) -> Int
  uses @quotes: Quotes[price]
=
  const quote = @quotes.price(item) within 100 * millisecond
    if error use fallback
  quote

test "a quote in time is used"
  given @quotes = slow_quotes(delay: 40 * millisecond, answer: 12)
  do price_or("tea", fallback: 10)
  expect result == 12

test "a late quote gives the fallback"
  given @quotes = slow_quotes(delay: 250 * millisecond, answer: 12)
  do price_or("tea", fallback: 10)
  expect result == 10

test "a quote exactly at the deadline is late"
  given @quotes = slow_quotes(delay: 100 * millisecond, answer: 12)
  do price_or("tea", fallback: 10)
  expect result == 10
```

```text una="test ."
test quotes "a quote in time is used" ... ok
test quotes "a late quote gives the fallback" ... ok
test quotes "a quote exactly at the deadline is late" ... ok

3 tests: 3 passed, 0 failed
```

When one `within` is inside another, only the outermost one whose deadline passed reports its time-out (`spec/27 §5` rule 5).

## The first to finish: `first of`

`first of` runs two or more branches as tasks. The first branch to return wins, and the others are canceled. A failed branch cancels nothing: the race goes on with the others, and it fails only when every branch fails, with the failure of the lowest-indexed branch (`spec/27 §6` rule 3). Each branch is a `handled` line, so a branch that can fail takes a handling clause (`spec/27 §6` rule 2). Use it for a fallback, or to ask several sources the same question and keep the first answer.

`ita.una`
```text
ita mirrors
  version 0.1.0
  edition 0.5

run
  entry mirrors
  grants
    console
```

`src/mirrors.una`
```una
module mirrors

pub kind FetchError = Unreachable | Corrupt

--- The size of a file on mirror `number`: mirror 1 is down.
size_on(number: Int) -> Int
  fails FetchError
=
  if number == 1 then fail Unreachable else 2048

size() -> Int
  fails FetchError
=
  first of
    size_on(1)
      if error pass
    size_on(2)
      if error pass

broken() -> Int
  fails FetchError
=
  first of
    size_on(1)
      if error pass
    size_on(1)
      if error fail Corrupt

name(failure: FetchError) -> Text
=
  when failure
    is Unreachable -> "Unreachable"
    is Corrupt -> "Corrupt"

pub main() -> Unit
  uses @console: Console[print]
=
  const found = size()
    if error use 0
  @console.print("size {found}")
  const lost = attempt broken()
  const shown = when lost
    is Ok(value) -> "size {value}"
    is Err(failure) -> name(failure)
  @console.print("broken: {shown}")
```

```text una="run ."
size 2048
broken: Unreachable
```

In `size`, mirror 1 fails and mirror 2 wins. In `broken`, both branches fail, so the race fails with the failure of the first branch, `Unreachable`, not with the `Corrupt` of the second.

When the outcome depends on which branch ends first, the engines may differ. The interpreter, and an executable under `--virtual-time`, run the branches one after another, in index order, and stop at the first that returns: the first branch that does not fail wins (`spec/27 §6` rule 4). An executable on the real clock runs them at the same time, and the faster one wins.

## What cancellation does

A task is canceled when the code around it no longer needs it:

- the losers of a `first of` (`spec/27 §6` rule 3);
- the tasks after a failed task of `together` (`spec/19 §6` rule 4);
- every task of a `tasks` statement whose block fails or is cut by a deadline (`spec/27 §7` rule 4);
- every task inside `e` when the deadline of `e within d` passes (`spec/27 §5` rule 5).

A canceled task stops at its next check point. An operation in progress completes, effects already performed stay, and the task leaves its frames as a failure does, so it holds no memory afterwards (`spec/27 §5` rule 5, `§7` rule 4). An `Http` request that is waiting when the losers of a race are canceled ends at once with the outcome `interrupted` in the trace (`spec/27 §6` rule 7). The trace ends each task that had not returned with a `cancelled` event, and the `within` with a `timeout` event (`spec/27 §5` rule 7).

In this test, each message takes 60 ms and the three tasks share a deadline of 100 ms:

```una
-- edition 0.5
module mail

import std.testing (elapse)
import std.time (Millisecond, millisecond)

pub capability Outbox
  op send(to: Int) -> Unit

--- A duration of at least zero.
pub kind Delay = Int of Millisecond where it >= 0

--- An outbox that takes `delay` for each message.
pub handler slow_outbox(delay: Delay) for Outbox
  op send(to) =
    elapse(delay)
    unit

deliver(to: Int) -> Unit
  uses @outbox: Outbox[send]
=
  @outbox.send(to)

send_all(people: List[Int]) -> Unit
  uses @outbox: Outbox[send]
=
  tasks
    for person in people
      start deliver(person)

pub send_in_time(people: List[Int]) -> Bool
  uses @outbox: Outbox[send]
=
  const sent = attempt send_all(people) within 100 * millisecond
  when sent
    is Ok(value) -> true
    is Err(failure) -> false

test "slow messages are cut at the deadline"
  given @outbox = slow_outbox(delay: 60 * millisecond)
  do send_in_time([1, 2, 3])
  expect result == false
```

The trace of the test, the end of what `una test --json .` prints, laid out with its keys in alphabetical order:

```text una="test --json ."
...
        {
          "args": {
            "to": "2"
          },
          "capability": "Outbox",
          "instance": "given:outbox",
          "op": "send",
          "outcome": {
            "kind": "ok",
            "value": "unit"
          },
          "seq": 2,
          "task": "s1.2"
        },
        {
          "outcome": {
            "kind": "cancelled"
          },
          "seq": 3,
          "task": "s1.3"
        },
        {
          "outcome": {
            "kind": "timeout"
          },
          "seq": 4
        }
...
```

The first message ends at 60 ms. The second was in progress when the deadline passed at 100 ms, so it completes, at 120 ms. The third task stops before it sends anything, and the `within` reports its time-out. `s1.3` is the path of the third task that the first `tasks` statement started (`spec/27 §7` rule 5).

## How the engines schedule tasks

- **The interpreter**, `una run` and `una test`, runs on one thread. The tasks of `together`, `together for` and `first of` run one after another, in index order. Started tasks take turns in one queue, first in, first out: a task runs until it waits, ends, or has passed 1024 check points while another task is ready (`spec/27 §8` rule 2). A policy call is one step: neither how long its `via` works nor how many tasks it starts moves the turns of the other tasks. In a run that serves live peers, a turn also ends once its policy calls have run for 10 milliseconds while another task was ready, so other requests keep getting their turns while a long one works. In a run whose serve engine serves live peers and whose program has a `tasks` statement, an `Http` request may run on a helper thread while its task waits, when a place for its socket is free (`spec/27 §8` rule 2).
- **The executable** of `una build` runs tasks on `--workers` threads, one per core by default, so tasks of one block can run at the same time ([`spec/27 §3`](../spec/27-tasks-and-time.md)). The order of the effects of different tasks then depends on timing; each task's own effects stay in their order (`spec/27 §8` rule 4).
- **Under `--virtual-time`** the executable follows the interpreter's schedule on one worker, so both engines give the same output, failure and trace (`spec/27 §8` rule 3).

## Timing labels: what the checker refuses and why

Una labels data by who may see it: `public`, `internal`, `secret` ([`spec/07`](../spec/07-information-flow.md)). A deadline adds a way for data to leak: whether a `within` timed out depends on how long `e` took, and how long `e` took can depend on `secret` data. If the program then prints a `public` line or updates a `public` binding only when the work finished in time, an observer learns something about the `secret` data from the time.

So the checker gives each `within` a **timing label**: the most private label of anything that can change how long `e` takes, such as the deadline itself, the data `e` reads and computes, and the handlers it calls (`spec/27 §5` rule 8, `spec/26 §7` rule 5). Then:

- the time-out carries that label, so `if error use v` gives a value with that label, and `if error pass` or `if error fail` are U4002 when it is above `public`;
- a place that `e` updates, an `edit` argument or the target of an assignment, must have at least that label (U4001);
- each operation inside `e` must accept that label, since the deadline decides whether it runs (U4003).

A `first of` has a timing label too, the join of its branches': timing decides the winner, so its value carries that label (`spec/27 §6` rule 8).

Here the deadline itself is `secret`, and `@console.print` accepts only `public` data. Whether the line is printed would show whether the `secret` deadline was long enough:

```una
-- edition 0.5
-- fails with U4003
module vault

import std.time (Millisecond)

pub greet(patience: secret Int of Millisecond) -> Unit
  uses @console: Console[print]
=
  @console.print("hello") within patience
    if error use unit
```

```text una="check ."
[U4003] Error: `@console.print` accepts `public` data, and it runs inside a `within` whose deadline can cut the code before it, depending on `secret` timing, which whether it runs would reveal
...
```

Here `bump` hashes a `secret` key before it updates the `public` count `tries`, so whether the update happens in time depends on the key:

```una
-- edition 0.5
-- fails with U4001
module vault

import std.time (millisecond)

hash(key: secret Int) -> secret Int
=
  var h: secret Int = 7
  for i in 0..key
    h = h * 31 + i
  h

bump(key: secret Int, edit tries: Int) -> Unit
=
  const h = hash(key)
  tries = tries + 1

pub attempts(key: secret Int) -> Int
=
  var tries = 0
  bump(key, edit tries) within 20 * millisecond
    if error use unit
  tries
```

```text una="check ."
[U4001] Error: `tries` has the label `public`, and whether this `within` lets its update happen depends on `secret` timing, which the update would reveal; the binding needs the label `secret` at least, written on its declaration
...
    │ Help: repair 1: write the label on the declaration of `tries`, as `var tries: secret ...`, or move the work on `secret` data out of the expression the `within` bounds
...
```

The repair the message names: move the work on `secret` data out of the expression that the `within` bounds. The deadline then times only `public` work:

```una
-- edition 0.5
module vault

import std.time (millisecond)

hash(key: secret Int) -> secret Int
=
  var h: secret Int = 7
  for i in 0..key
    h = h * 31 + i
  h

bump(edit tries: Int) -> Unit
=
  tries = tries + 1

pub attempts(key: secret Int) -> Int
=
  const h = hash(key)
  var tries = 0
  bump(edit tries) within 20 * millisecond
    if error use unit
  tries
```

Two more sources raise a timing label. Tasks that run beside `e` count, since they share the machine with it (`spec/27 §11`). And in a program whose started tasks or races make `Http` requests, every `within` is at least `internal`, since a canceled request can keep running on a helper thread for a moment (`spec/26 §7` rule 5, [Known limits](known-limits.md#tasks-and-timing)).

## Taking turns: `limiter`

A service outside the program often sets a rate: a bank that takes at most 3 payouts a second, an API that answers 20 requests a second. A program that sends faster is refused, or blocked. A **limiter** keeps the program under such a rate. It is a handler of the capability `Limit` of the module `std.limit`. `Limit` has one operation, `acquire() -> Unit`, which asks for a turn; it can fail with the kind `Limited`, whose one variant is `RateLimited`, and it accepts `internal` data (`spec/27 §10` rule 1). A package of edition `0.4` or later reads the module with `import std.limit (Limit, Limited, limiter)`.

**How it counts.** `limiter(at_most: n, per: p, waiting: w)` keeps a bucket of `n` tokens that refills evenly over `p` milliseconds: one token every `p / n` milliseconds, and never more than `n` at once (`spec/27 §10` rule 3). A call of `acquire` takes a token:

- **at once,** when a token is left and no other call is waiting for one;
- **after a wait,** in a queue served first come, first served, when no token is left and fewer than `w` calls are already waiting;
- **never,** when `w` calls are already waiting: it fails at once with `RateLimited`, the one failure of `Limited`. With `waiting: 0`, a call that finds no token fails at once.

So `n` is the burst the service tolerates, `p / n` the steady pace after it, and `w` how much work may queue up before the program sheds it. Each argument is a proof obligation: `at_most >= 1`, `per >= 1` and `waiting >= 0`, or U5001 (`spec/27 §10` rule 2).

**Installing one.** `with @x = limiter(...)` installs a limiter for one statement, and a `given` line installs one for an example. Each installation is one bucket, shared by everything that uses `@x` during that statement, the tasks that a `tasks` statement inside it starts included (`spec/27 §10` rule 2). A function that needs a turn says so with `uses @x: Limit[acquire]`, and the code that calls it chooses the rate.

`ita.una`
```text
ita payouts
  version 0.1.0
  edition 0.5
```

`src/payouts.una`
```una
module payouts

import std.limit (Limit, Limited, limiter)
import std.time (Millisecond, millisecond, second)

--- How long one payout may wait for its token: a deadline is at least 1 ms.
pub kind Patience = Int of Millisecond where it >= 1 * millisecond

--- One for a call that took a token, zero for one the limiter refused.
served(outcome: internal Result[Unit, internal Limited]) -> internal Int
=
  when outcome
    is Ok(took) -> 1
    is Err(failure) -> 0

--- How many of `count` payouts went out: each takes a token, or is dropped when none comes.
pub send_all(count: Int) -> internal Int
  uses @bank: Limit[acquire]
=
  var sent: internal Int = 0
  for payout in 1..count
    const outcome = attempt @bank.acquire()
    sent = sent + served(outcome)
  sent

--- How many of `count` payouts went out when each waits at most `patience` for its token.
pub send_patiently(count: Int, patience: Patience) -> internal Int
  uses @bank: Limit[acquire]
=
  var sent: internal Int = 0
  for payout in 1..count
    const outcome = attempt @bank.acquire() within patience
    const one = when outcome
      is Ok(took) -> 1
      is Err(failure) -> 0
    sent = sent + one
  sent

test "a burst of three goes out at once, and nothing waits"
  given @bank = limiter(at_most: 3, per: second, waiting: 0)
  do send_all(5)
  expect result == 3

test "with room to wait, every payout goes out"
  given @bank = limiter(at_most: 3, per: second, waiting: 8)
  do send_all(5)
  expect result == 5

test "a payout that would wait past its deadline is dropped"
  given @bank = limiter(at_most: 3, per: second, waiting: 8)
  do send_patiently(5, patience: 200 * millisecond)
  expect result == 4

test "a deadline longer than the wait for a refill drops nothing"
  given @bank = limiter(at_most: 3, per: second, waiting: 8)
  do send_patiently(5, patience: 400 * millisecond)
  expect result == 5
```

```text una="test ."
test payouts "a burst of three goes out at once, and nothing waits" ... ok
test payouts "with room to wait, every payout goes out" ... ok
test payouts "a payout that would wait past its deadline is dropped" ... ok
test payouts "a deadline longer than the wait for a refill drops nothing" ... ok

4 tests: 4 passed, 0 failed
```

The first test leaves no room to wait: three payouts take the burst, and the fourth and fifth find no token and fail. In the second, the fourth payout waits 333 ms for the next token and the fifth another 333 ms. The tests take no real time: a test runs on a virtual clock, and a wait for a refill moves that clock to the refill (`spec/27 §10` rule 3, `spec/26 §8`). `una run` and an executable wait on the real clock.

**Why `served` takes an `internal` value.** Whether a token was left depends on how fast the code that shares the bucket ran, which is timing. So `Limited` is labeled `internal`: `attempt @bank.acquire()` gives an `internal` `Result`, and a value computed from it, such as the count `sent`, is `internal` too (`spec/27 §10` rule 4). For the same reason `if error pass` and `if error fail` on `acquire` are U4002, since they would pass an `internal` failure to a caller that may treat it as `public`, and `@console.print` of a value computed from it is refused unless a `trusted` policy releases it. `acquire` accepts `internal`, so it may be called in a branch on `internal` data, and a call under a `secret` branch is U4003.

### `acquire` under a deadline

A wait for a token is an **interruptible** wait: a deadline cuts it, as it cuts an `Http` request (`spec/26 §7` rule 3, `spec/27 §5` rule 6). When the earliest deadline that covers the call passes, the call takes no token, leaves the queue and fails with `RateLimited`. Three constructs set such a deadline:

- **`within`.** In `send_patiently` above, each payout waits at most `patience`. With a token every 333 ms, the fourth payout's token comes at 333 ms, after its deadline of 200 ms: the call fails at 200 ms and the payout is dropped. The fifth payout starts at 200 ms and gets that token 133 ms later, so 4 payouts go out. With a patience of 400 ms every wait ends in time. The `within` reports its time-out as usual: the cut `acquire` is never the failure of a `within` that finished in time (`spec/27 §5` rule 6).
- **`for ever within`.** Each iteration of the loop has its own deadline, and an `acquire` still waiting when it passes fails with `RateLimited`. The iteration then runs on to its end, and the next one gets a new deadline (`spec/26 §7` rule 3). The loop below forwards readings at most 20 a second, and marks a reading skipped when no token comes within its iteration's 100 ms:

`ita.una`
```text
ita relay
  version 0.1.0
  edition 0.5

run
  entry relay
  grants
    files "." write
```

`src/relay.una`
```una
module relay

import std.limit (Limit, limiter)
import std.time (millisecond, second)

--- Whether the next reading may go: `false` when the iteration's deadline came first.
turn() -> internal Bool
  uses @gate: Limit[acquire]
=
  const outcome = attempt @gate.acquire()
  when outcome
    is Ok(took) -> true
    is Err(failure) -> false

--- Forwards `count` readings at the limiter's rate. A reading that gets no token within its
--- iteration's 100 ms is marked skipped, and the next iteration goes on; `status.txt` holds
--- the fate of the last reading.
forward(count: Int) -> Unit
  uses @gate: Limit[acquire]
  uses @files: Files[write]
  diverges
=
  var done = 0
  for ever within 100 * millisecond
    stop when done == count
    const go = turn()
    const line = if go then "reading {done} forwarded" else "reading {done} skipped"
    @files.write(path: "status.txt", content: line)
      if error use unit
    done = done + 1

pub main() -> Unit
  uses @files: Files[write]
  diverges
=
  forward(50) with @gate = limiter(at_most: 20, per: second, waiting: 1)
```

- **`first of`.** When another branch wins the race, a branch still waiting in `acquire` is canceled, and its call ends with the outcome `interrupted` in the trace, with no token taken (`spec/27 §6` rule 7, `§10` rule 3). Which branch wins is timing, so the race is checked as a deadline is, below.

### The timing label of a cut `acquire`

Whether a deadline cuts the wait depends on how long the code before it took. If that time depends on `secret` data, the outcome of `acquire` would tell an observer something about the `secret` data, and `Limited` is only `internal`. So the timing label of the code a deadline bounds must not be above `internal` when that code can reach `acquire`, whatever handler serves it. Otherwise the checker refuses the construct with U4001: at the `within` (`spec/27 §5` rule 8), at the `for ever within` loop (`spec/26 §7` rule 5), or at the `first of` whose branch can reach `acquire` (`spec/27 §6` rule 8). The rule counts `acquire` of `std.limit` only: a capability of your package that happens to be called `Limit` is not cut by a deadline, and is checked as any other.

Here `screen` computes a risk score whose cost grows with the `secret` account history, then waits for a token, all inside a `within` of 250 ms. Whether the wait is cut at 250 ms would show how long the score took:

`ita.una`
```text
ita screening
  version 0.1.0
  edition 0.5
```

`src/screening.una`
```una
-- fails with U4001
module screening

import std.limit (Limit, limiter)
import std.time (millisecond, second)

--- A risk score whose cost grows with the `secret` account history.
score(history: secret Int) -> secret Int
=
  var risk: secret Int = 0
  for step in 0..<history
    risk = (risk * 31 + step) mod 1009
  risk

--- Whether a token came: the payout goes out only with one.
cleared() -> internal Bool
  uses @bank: Limit[acquire]
=
  const outcome = attempt @bank.acquire()
  when outcome
    is Ok(took) -> true
    is Err(failure) -> false

--- Screens a payout, then waits for a token at the bank's limiter.
screen(history: secret Int) -> internal Bool
=
  const risk = score(history)
  const sent = cleared() with @bank = limiter(at_most: 3, per: second, waiting: 8)
  sent

pub pay(history: secret Int) -> secret Bool
=
  const sent = screen(history) within 250 * millisecond
    if error use false
  sent
```

```text una="check ."
[U4001] Error: the deadline of this `within` can make `Limit.acquire` fail with `RateLimited`, and whether it does depends on the binding `history`, labeled above the `internal` that the failure of `Limit.acquire` carries; the expression's timing label is `secret`
...
    │ Help: repair 1: move the work on data above `internal` out of the expression the `within` bounds
...
```

The repair is the one the message names: compute the score in `pay`, before the `within`, and let `screen` only wait for the token, so that the deadline times no work on `secret` data. The same package with an `internal` history is accepted as well, since the timing label is then `internal`, the failure label of `Limited`. The conformance suite holds both sides of the rule for each construct, such as `tests/conformance/security/within_acquire_secret`, `tests/conformance/security/for_ever_within_acquire_secret` and `tests/conformance/security/first_of_acquire_secret`, each refused, and `tests/conformance/security/for_ever_within_acquire_internal` and `tests/conformance/security/first_of_acquire_internal`, accepted.

The limiter adds one more check at the place it is installed: the timing of the statement a `with` scopes over, the tasks that run beside it included, must not be above `internal` either, since it decides whether a token is left. Otherwise the `with` binding is U4001, naming what raised the label (`spec/27 §10` rule 4). This also covers `waiting: 0`, where a task's own timing decides whether its call fails.

**When to use it.** Use a limiter when a service you call sets a rate, or when the program must not spend a resource faster than a known pace. Choose `waiting` from how much delay the work can bear: `0` to shed load at once, a small number to absorb a burst. Put a deadline around `acquire` when a late turn is worth less than none. A grant's own limits, such as `--grant 'http:https://example.com;10/second'` ([grants](configure/run/grants.md)), bound the host's requests for the whole run; a limiter bounds what a part of the program does, with a rate the code chooses (`spec/27 §9`).

## Before edition 0.4

In a package of an earlier edition, a `tasks`, `start` or `first of` line does not parse (U0101), `within` is a name, and `import std.limit` is U1001, since the module does not exist there (`spec/27 §10` rule 1). From edition `0.4`, `within` is reserved wherever it is not a deadline, so a function named `within` is U0103 (`spec/27 §5` rule 1, `§6` rule 1, `§7` rule 1):

```una
-- edition 0.3
-- fails with U0101
module orders

note(order: Int) -> Unit = unit

pub send_all(orders: List[Int]) -> Unit
=
  tasks
    for order in orders
      start note(order)
```

## When to use which

- **`together`**: a fixed number of independent computations, or one per element of a list, whose results the code needs next.
- **`tasks` and `start`**: work that only has effects, one task per item, with a bound on how many run at once.
- **`within`**: work that must not take longer than a known time, with a fallback when it does.
- **`first of`**: several ways to get the same value, where the first answer is enough.
- **`limiter`**: work that must not go faster than a rate that a service sets, with a queue of a chosen length for the calls that wait.

## Diagnostics

- U0101: `tasks`, `start` or `first of` before edition `0.4`.
- U0103: `within` as a name from edition `0.4`.
- U1001: `import std.limit` before edition `0.4`.
- U2011: a started expression whose type is not `Unit`.
- U2023: a task that assigns, edits or takes a binding declared outside it.
- U2028: a deadline that is not an `Int of Millisecond`.
- U2035: a `start` outside the block of a `tasks` statement, or with a `with` clause; a `first of` with fewer than two branches.
- U3007: a `within` without an `if error` clause or `attempt`.
- U3029: a started task that can fail.
- U4001, U4002, U4003: a time-out that would reveal data above the label of the place, the failure or the operation it reaches; a deadline that can cut `acquire` in code whose timing label is above `internal`; a `limiter` installed over a statement whose timing label is above `internal`; `if error pass` or `if error fail` on `acquire`; a call of `acquire` under a `secret` branch.
- U5001: a deadline or a bound below 1, or a `limiter` with `at_most` or `per` below 1 or `waiting` below 0.

`una explain <code>` prints the explanation of each.
