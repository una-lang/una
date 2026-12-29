---
construct: std.collections
editions: ["0.5"]
spec: ["spec/01", "spec/13 §7", "spec/21 §2", "spec/28 §1", "spec/28 §2", "spec/28 §3", "spec/28 §4", "spec/28 §5", "spec/28 §6", "spec/28 §7", "spec/28 §8", "spec/28 §9", "spec/28 §10", "spec/28 §11", "spec/29 §17"]
codes: [U0101, U1001, U1002, U2001, U2020, U2025, U5001]
---

# Collections: `std.collections`, `Map.update`, `Array`, `Matrix` and `Tensor`

## What it does

A collection is one value that holds many values. Every edition has `List[T]`, a sequence, and `Map[K, V]`, a table from keys to values kept in key order ([`for`](../control-flow/for.md) walks both). Edition `0.5`, a preview, adds the collections that most algorithms need, and this page teaches them:

- **The module `std.collections`**: a stack, a queue, an ordered set, a hash map, a hash set, a priority queue and a bit set. Each one does a few operations fast, and the table below gives the cost of the main ones.
- **`Map.update`**: changes the value at one key of a `Map` in one statement, with a starting value for a key the map does not have yet. A `HashMap` has the same method.
- **`Array`, `Matrix` and `Tensor`**: dense values of a fixed shape, a length, rows and columns, or a list of lengths, whose numeric elements sit in one buffer. They bring the numeric kernels: sums, inner products, matrix products and solves of linear systems.
- **The labels `with:` and `and:`**: in edition `0.5`, the words `with` and `and` can label an argument of a call, as in `a.dot(with: b)` and `c.add_product(of: a, and: b)`.

Which one to use:

| You need | Use | Its key operation costs |
| --- | --- | --- |
| The last item first (undo, nested brackets, depth-first search) | `Stack[T]` | `push` and `pop` in O(1) amortized |
| The first item first (a work line, breadth-first search) | `Queue[T]` | `push`, `pop` and both ends in O(1) amortized |
| Distinct items in order, ranges of them, unions and differences | `Set[T]` | `has`, `add`, `remove` in O(log n); `between` in O(log n + k) |
| Lookup by a key, in the order keys were added | `HashMap[K, V]`, `HashSet[T]` | `get`, `set`, `has`, `add` in O(\|k\|) expected |
| Lookup by a key, listed in key order | `Map[K, V]` (prelude) | `get`, `set`, `update` in O(log n) |
| The item of the least, or greatest, priority next (scheduling, shortest paths) | `PriorityQueue[T, P]` | `push` and `pop` in O(log n) |
| Membership of the integers 0 to n - 1, one bit each | `BitSet` | `has`, `add`, `remove` in O(1) |
| Numbers by position, vectors, matrices, tensors | `Array[T]`, `Matrix[T]`, `Tensor[T]` | `get` and `set` in O(1); a matrix product O(m k n) |

Here n is the size of the collection, k the number of items a range lists, and \|k\| the size of a key. "Amortized" means that a single call may take longer, when a buffer grows, but a run of n calls takes O(n) in all. "Expected" means the average over the table's random hashing key, which no input can choose against.

All of them are values, as a list is. An update changes the value held by one binding, in place when no other binding holds it, and every other binding keeps what it had.

New code should use edition `0.5`. Every sample on this page is a whole package of edition `0.5`: its `ita.una`, and its source under `src/`. `una ita lock` writes its `ita.lock`. Each one was checked with `una check --tier 1`, which proves every obligation, and run with `una run`; the output shown is what the run printed.

## Forms

In the grammar below, each rule gives a name, `=`, what the name stands for and `;`, quoted words are written as shown, `[ ]` marks an optional part, `{ }` a part that may repeat and `|` separates alternatives.

```ebnf
import_line     = "import" "std.collections" "(" name { "," name } ")" ;
update_stmt     = "edit" place "." method "(" [ args ] ")" ;
removal_binding = ( "const" | "var" ) lower_ident "=" "edit" place "." method "(" ")" ;
label           = lower_ident | "with" | "and" ;
arg             = [ label ":" ] expr ;
```

- **The import.** The types and the functions that make an empty collection come from `std.collections` by name: `import std.collections (Queue, empty_queue)`. The methods need no import: a method is found by the type of the value before the dot.
- **Updates.** A method that changes its receiver, such as `push`, `pop`, `add`, `set` or `update`, is written with `edit` before the receiver, which must be a `var` binding or another editable place. The call is a whole statement, or the whole value of a `const` when it gives something back, as `pop` does.
- **Reads** take no `edit`: `peek`, `has`, `get`, `items`, `len`.
- **Labels.** Every argument after the receiver has a label, the name of its parameter: `push(item: x)`, `between(low: a, high: b)`. In edition `0.5` a label may also be one of the keywords `with` and `and`, only right before `:`.

### `std.collections`

| Type | Made by | Updates (with `edit`) | Reads |
| --- | --- | --- | --- |
| `Stack[T]` | `empty_stack()`, `xs.to_stack()` | `push(item:)`, `pop()` | `peek()`, `items()`, `len` |
| `Queue[T]` | `empty_queue()`, `xs.to_queue()` | `push(item:)`, `pop()`, `push_front(item:)`, `pop_back()` | `peek()`, `peek_back()`, `items()`, `len` |
| `Set[T]`, `T: Ord` | `empty_set()`, `xs.to_set()` | `add(item:)`, `remove(item:)` | `has(item:)`, `first()`, `last()`, `between(low:, high:)`, `items()`, `union(other:)`, `intersection(other:)`, `difference(other:)`, `is_subset(of:)`, `with(item:)`, `without(item:)`, `len` |
| `HashMap[K, V]`, `K: Eq` | `empty_hash_map()`, `es.to_hash_map()` | `set(key:, value:)`, `remove(key:)`, `update(key:, initial:, change:)` | `has(key:)`, `get(key:)`, `keys()`, `values()`, `entries()`, `same_entries(as:)`, `with(key:, value:)`, `without(key:)`, `len` |
| `HashSet[T]`, `T: Eq` | `empty_hash_set()`, `xs.to_hash_set()` | `add(item:)`, `remove(item:)` | as a `Set`, without `first`, `last` and `between`, plus `same_items(as:)` |
| `PriorityQueue[T, P]`, `P: Ord` | `lowest_first()`, `highest_first()` | `push(item:, priority:)`, `pop()`, `pop_ranked()` | `peek()`, `peek_priority()`, `items()`, `len` |
| `BitSet` | `empty_bit_set(size:)` | `add(item:)`, `remove(item:)` | `has(item:)`, `first()`, `last()`, `items()`, `union(other:)`, `intersection(other:)`, `difference(other:)`, `is_subset(of:)`, `size`, `len` |

`pop`, `peek` and their kin give an `Option`: `None` when the collection is empty, never a failure. `pop_ranked` gives a `Ranked[T, P]`, a record with the fields `item` and `priority`. The order in which each type lists its items (`items()`, a `for` loop, printing) is fixed: a stack from the top, a queue from the front, a set and a bit set in ascending order, a hash map and a hash set in the order the keys were first added, and a priority queue in the order `pop` would give.

### `Map.update`

```una
-- edition 0.5
module stock

pub restock(counts: Map[Text, Int], sku: Text, quantity: Int) -> Map[Text, Int]
=
  var stock = counts
  edit stock.update(key: sku, initial: 0, change: fn(n) -> n + quantity)
  stock
```

`update` calls `change` exactly once: with the value at `key`, or with `initial` when the map has no `key`, and stores the result at `key`. It replaces the three lines of a `get`, a `when` on the `Option` and a `set`.

### `Array`, `Matrix` and `Tensor`

| Made by | Shape | Element access |
| --- | --- | --- |
| `array(xs)`, `array_filled(length:, value:)` | `a.len` | `a.get(index:)`, `a.at(index:)`, `edit a.set(index:, item:)` |
| `matrix(rows:, columns:, elements:)`, `matrix_filled(rows:, columns:, value:)`, `matrix_diagonal(values:)` | `m.rows`, `m.columns` | `m.get(row:, column:)`, `m.at(row:, column:)`, `edit m.set(row:, column:, item:)` |
| `tensor(shape: [...], elements:)`, `tensor_filled(shape: [...], value:)` | `t.rank`, `t.dim(axis:)` | `t.get(at: [...])`, `t.at(at: [...])`, `edit t.set(at: [...], item:)` |

`Array[T]` takes any element type; `Matrix[T]` and `Tensor[T]` take `F64` or a fixed-width integer, `I8` to `U64`. Elements are given row by row (row-major order). `get` and `set` require an index in range, and the verifier proves it at each call; `at` gives an `Option` and needs no proof.

The operations, on numeric elements:

- **Element by element:** `x + y`, `x - y` and `-x` on two values of one shape; `k * x`, `x * k` and `x / k` with a number `k`; `x.map(each: f)`, `x.zip_map(with: y, each: g)`, `edit x.update(each: f)`, `x.fold(initial: v, step: g)`, `x.multiply_elements(by: y)`.
- **Views,** which share the elements and cost O(1): `a.slice(from:, until:)`, `m.row(index:)`, `m.column(index:)`, `m.block(row_from:, row_until:, column_from:, column_until:)`, `m.transpose()`, `t.permute(axes: [...])`, `t.reshape(shape: [...])`.
- **Reductions** (`F64`): `a.sum()`, `m.row_sums()`, `m.column_sums()`, `t.sum(axis:)`, `a.dot(with: b)`, `a.norm2()`, `x.all_finite()`, and `x.to_finite()`, an `Option` of the same value whose elements are `Finite64`.
- **Products and solves** (`F64`): `a.multiply(by: b)`, `m.multiply_array(by: v)`, `edit c.add_product(of: a, and: b)`, `edit y.add_scaled(x:, by: k)`, `t.contract(with: u, axis:, other:)`, `a.lu()`, `a.solve(rhs: b)`, `a.solve_array(rhs: v)`, `a.cholesky()`.

There is no `*` between two dense values: write `multiply(by:)` for the matrix product and `multiply_elements(by:)` for the product element by element.

## Examples

### A stack: days until a warmer day

For each day of a forecast, the number of days until a warmer one. Comparing each day with every later day costs O(n²). A stack of the days still waiting gives O(n): a new day settles every waiting day that is colder, from the top of the stack down, then waits itself.

`ita.una`

```una
ita warmer
  version 0.1.0
  edition 0.5

run
  entry warmer
  grants
    console
```

`src/warmer.una`

```una
module warmer

import std.collections (Stack, empty_stack)

-- For each day, how many days pass until a warmer one; 0 when none comes.
-- The stack holds the days still waiting, their temperatures falling from
-- the bottom up. Each day is pushed once and popped at most once: O(n).
pub wait_for_warmer(temps: Array[Int]) -> Array[Int]
=
  var waits = array_filled(length: temps.len, value: 0)
  var waiting: Stack[Int] = empty_stack()
  for day in 0..<temps.len
    const today = temps.get(index: day)
    for until waiting.len == 0 decreases waiting.len
      const earlier = waiting.peek().or_else(default: -1)
      stop when earlier < 0 or earlier >= temps.len
      stop when temps.get(index: earlier) >= today
      const resolved = edit waiting.pop()
      edit waits.set(index: earlier, item: day - earlier)
    edit waiting.push(item: day)
  waits

pub main() -> Unit
  uses @console: Console[print]
=
  const temps = array([73, 74, 75, 71, 69, 72, 76, 73])
  @console.print("{wait_for_warmer(temps)}")
```

`una run` prints:

```text
array([1, 1, 4, 2, 1, 1, 0, 0])
```

The inner loop is a [`for until`](../control-flow/for-ever.md) whose measure is `waiting.len`: `pop` makes it smaller, so the verifier proves that the loop ends. The verifier knows nothing about which days the stack holds, so the line `stop when earlier < 0 or earlier >= temps.len` is what proves that `temps.get(index: earlier)` and `waits.set(index: earlier, ...)` are in range.

### A queue: breadth-first search

The fewest links from one router to each other router. A queue gives the routers back in the order they were reached, so the first time the search reaches a router, it has reached it by the fewest links.

`ita.una`

```una
ita hops
  version 0.1.0
  edition 0.5

run
  entry hops
  grants
    console
```

`src/hops.una`

```una
module hops

import std.collections (Queue, empty_queue)

-- Breadth-first search: the fewest links from `start` to each node, or -1
-- for a node it cannot reach. A node enters the queue only when it is first
-- reached, so the search pops at most `links.len` times: O(nodes + links).
pub hops_from(links: List[List[Int]], start: Int) -> Array[Int]
  requires 0 <= start and start < links.len
=
  var hops = array_filled(length: links.len, value: -1)
  var frontier: Queue[Int] = empty_queue()
  edit hops.set(index: start, item: 0)
  edit frontier.push(item: start)
  for step in 0..<links.len
    const next = edit frontier.pop()
    const node = next.or_else(default: -1)
    stop when node < 0 or node >= hops.len
    const reached = hops.get(index: node)
    for neighbor in links.at(index: node).or_else(default: [])
      if 0 <= neighbor and neighbor < hops.len
        if hops.get(index: neighbor) == -1
          edit hops.set(index: neighbor, item: reached + 1)
          edit frontier.push(item: neighbor)
  hops

pub main() -> Unit
  uses @console: Console[print]
=
  -- Six routers and their links; router 5 is cut off.
  const links = [[1, 2], [0, 3], [0, 3, 4], [1, 2], [2], []]
  @console.print("{hops_from(links, start: 0)}")
```

`una run` prints:

```text
array([0, 1, 1, 2, 2, -1])
```

Each router enters the queue at most once, when `hops` still holds -1 for it, so `links.len` pops are enough, and the search is O(routers + links).

### A bit set: the sieve of Eratosthenes

A `BitSet` of size n holds the integers from 0 to n - 1, one bit each: n / 64 words of memory, and `has`, `add` and `remove` in O(1).

`ita.una`

```una
ita sieve
  version 0.1.0
  edition 0.5

run
  entry sieve
  grants
    console
```

`src/sieve.una`

```una
module sieve

import std.collections (BitSet, empty_bit_set)

-- The sieve of Eratosthenes: one bit per number below `limit`. Each prime p
-- crosses out p * p, p * (p + 1), ... up to the limit, so the work is
-- O(n log log n) and the bits take n / 64 words.
pub composites_below(limit: Int) -> BitSet
  requires limit >= 2
=
  var composite = empty_bit_set(size: limit)
  for p in 2..<limit
    stop when p * p >= limit
    if not composite.has(item: p)
      for k in p..<limit
        const multiple = p * k
        stop when multiple >= composite.size
        if 0 <= multiple
          edit composite.add(item: multiple)
  composite

pub primes_below(limit: Int) -> List[Int]
  requires limit >= 2
=
  const composite = composites_below(limit)
  var primes: List[Int] = []
  for n in 2..<limit
    if not composite.has(item: n)
      primes = primes.append(item: n)
  primes

pub main() -> Unit
  uses @console: Console[print]
=
  const composite = composites_below(100000)
  @console.print("{primes_below(60)}")
  @console.print("{100000 - 2 - composite.len} primes below 100000")
```

`una run` prints:

```text
[2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53, 59]
9592 primes below 100000
```

`add` requires an item from 0 to `size - 1`. The line `stop when multiple >= composite.size` and the guard `if 0 <= multiple` prove it.

### An ordered set: reconciling two ledgers

A `Set` keeps its items in ascending order, so `between` lists a range in O(log n + k), and `union`, `intersection` and `difference` walk two sets side by side in O(n + m).

`ita.una`

```una
ita reconcile
  version 0.1.0
  edition 0.5

run
  entry reconcile
  grants
    console
```

`src/reconcile.una`

```una
module reconcile

import std.collections (Set, to_set)

-- Reconciles the transfers a bank reports with those the books record. A
-- transfer id is the day, as yyyymmdd, times 1000 plus its number that day,
-- so the ordered set keeps each day's transfers together.
-- Each set operation is a merge: O(n + m).
pub kind Report
  missing_in_books: List[Int]
  unknown_to_bank: List[Int]
  matched: Int

pub reconcile(bank: Set[Int], books: Set[Int]) -> Report
=
  const missing = bank.difference(other: books).items()
  const unknown = books.difference(other: bank).items()
  const matched = bank.intersection(other: books).len
  Report(missing_in_books: missing, unknown_to_bank: unknown, matched: matched)

-- The transfers of one day: a range query, O(log n + k).
pub on_day(ids: Set[Int], day: Int) -> List[Int]
=
  const first = day * 1000
  ids.between(low: first, high: first + 999)

pub main() -> Unit
  uses @console: Console[print]
=
  -- The bank's file repeats a line; `to_set` keeps each id once.
  const bank_lines = [20261201001, 20261201002, 20261202001, 20261202001, 20261202002]
  const bank = bank_lines.append(item: 20261203001).to_set()
  const books = [20261201001, 20261202002, 20261201002, 20261203001, 20261203002].to_set()
  const report = reconcile(bank, books: books)
  @console.print("matched {report.matched}")
  @console.print("missing in the books: {report.missing_in_books}")
  @console.print("unknown to the bank: {report.unknown_to_bank}")
  @console.print("2 December: {on_day(bank.union(other: books), day: 20261202)}")
```

`una run` prints:

```text
matched 4
missing in the books: [20261202001]
unknown to the bank: [20261203002]
2 December: [20261202001, 20261202002]
```

`to_set` turns a list into a set and drops the repeated line of the bank's file. It is a function of `std.collections`, so it is imported by name, and called with method syntax on the list.

### `update` on a hash map and on a map

Statistics per route of a web service, from a list of timed requests. `update` folds each sample into the record of its route in one statement; the same method on a `Map` counts a histogram.

`ita.una`

```una
ita latency
  version 0.1.0
  edition 0.5

run
  entry latency
  grants
    console
```

`src/latency.una`

```una
module latency

import std.collections (HashMap, empty_hash_map)

pub kind Sample
  route: Text
  millis: Int in 0..60000

pub kind Stats
  count: Int
  total: Int
  worst: Int

-- One pass over the samples, one `update` per sample and per table:
-- O(n) expected for the hash map, O(n log b) for the b buckets of the
-- ordered map.
pub summarize(samples: List[Sample]) -> HashMap[Text, Stats]
=
  var by_route: HashMap[Text, Stats] = empty_hash_map()
  const fresh = Stats(count: 0, total: 0, worst: 0)
  for sample in samples
    const ms = sample.millis
    edit by_route.update(key: sample.route, initial: fresh,
      change: fn(s) -> Stats(count: s.count + 1, total: s.total + ms, worst: max(s.worst, b: ms))
    )
  by_route

-- A histogram in buckets of 100 ms. A `Map` lists its keys in order, so the
-- buckets print from the fastest to the slowest.
pub histogram(samples: List[Sample]) -> Map[Int, Int]
=
  var buckets: Map[Int, Int] = empty_map()
  for sample in samples
    edit buckets.update(key: sample.millis / 100 * 100, initial: 0, change: fn(n) -> n + 1)
  buckets

pub main() -> Unit
  uses @console: Console[print]
=
  const samples = [Sample(route: "/search", millis: 120), Sample(route: "/login", millis: 40),
    Sample(route: "/search", millis: 310), Sample(route: "/cart", millis: 95),
    Sample(route: "/login", millis: 55), Sample(route: "/search", millis: 180)
  ]
  const stats = summarize(samples)
  for entry in stats.entries()
    const s = entry.value
    if s.count > 0
      @console.print("{entry.key}: calls {s.count}, mean {s.total / s.count} ms, worst {s.worst} ms")
  @console.print("{histogram(samples)}")
```

`una run` prints:

```text
/search: calls 3, mean 203 ms, worst 310 ms
/login: calls 2, mean 47 ms, worst 55 ms
/cart: calls 1, mean 95 ms, worst 95 ms
{0: 3, 100: 2, 300: 1}
```

The hash map lists the routes in the order they first appeared; the `Map` lists its buckets in key order. The lambda given as `change` reads `ms`, a `const` of the loop body. The mean is an integer division, so 610 / 3 prints 203. The `if s.count > 0` is what proves the division safe: the verifier does not know what the map holds.

### Lists inside a map or a list: grow each one once

The adjacency lists of a transit network, from a list of links: for each stop, the stops it links to. A first draft reads the list of a stop with `get`, appends, and stores it back with `set`. That draft is correct, and it is quadratic today. The map still holds the list when `append` runs, so the list has two holders and `append` copies it. A list held in a `Map` value or in a `List` element is not updated in place yet, so n appends to lists that grow to O(n) items cost O(n²) in all. `update` does not avoid this today: it takes the same steps, and the same copy shows in its timings. The tracking card is [una#3063](https://github.com/una-lang/una/issues/3063), and until it is closed this page shows the form that stays linear. A `var` list grows in amortized O(1), so build each list in a `var` of its own, and put it into the map once, finished.

`ita.una`

```una
ita network
  version 0.1.0
  edition 0.5

run
  entry network
  grants
    console
```

`src/network.una`

```una
module network

pub kind Link
  start: Int in 0..999
  end: Int in 0..999

const stride: Int = 1000

-- The direct form: read the list of a stop, append, store it again. The map
-- still holds the list when `append` runs, so each call copies it: n links
-- cost O(n^2) while a stop has O(n) neighbours.
pub neighbours_direct(links: List[Link]) -> Map[Int, List[Int]]
=
  var by_stop: Map[Int, List[Int]] = empty_map()
  for link in links
    const row = by_stop.get(key: link.start).or_else(default: [])
    edit by_stop.set(key: link.start, value: row.append(item: link.end))
  by_stop

-- The linear form: one code `start * 1000 + end` per link, sorted, then one
-- pass. The list of the current stop is a `var` of its own, which `append`
-- grows in place, and each finished list goes into the map once: O(n log n)
-- for the sort, O(n) for the pass. Each branch of the `if` ends with its own
-- update of `row`; an update after the `if` would copy the list.
pub neighbours(links: List[Link]) -> Map[Int, List[Int]]
=
  var codes: List[Int] = []
  for link in links
    codes = codes.append(item: link.start * stride + link.end)
  var by_stop: Map[Int, List[Int]] = empty_map()
  var stop = -1
  var row: List[Int] = []
  for code in codes.sort()
    if code / stride == stop
      row = row.append(item: code mod stride)
    else
      if stop >= 0
        edit by_stop.set(key: stop, value: row)
      stop = code / stride
      row = [code mod stride]
  if stop >= 0
    edit by_stop.set(key: stop, value: row)
  by_stop

pub main() -> Unit
  uses @console: Console[print]
=
  const links = [Link(start: 7, end: 3), Link(start: 3, end: 7), Link(start: 3, end: 12),
    Link(start: 12, end: 3), Link(start: 7, end: 12), Link(start: 12, end: 7)
  ]
  const fast = neighbours(links)
  @console.print("{fast}")
  @console.print("same as the direct form: {fast == neighbours_direct(links)}")
```

`una run` prints:

```text
{3: [7, 12], 7: [3, 12], 12: [3, 7]}
same as the direct form: true
```

`neighbours` codes each link as `start * 1000 + end`, sorts the codes, and walks them once. Links of one stop are next to each other, so the walk grows `row`, the list of the current stop, and stores it with one `set` when the stop changes. Three rules keep it linear:

- **Do not append into the map.** Collecting the lists in a map by appending per key, and assembling them at the end, is still quadratic: every append copies the list the map holds.
- **End each branch with its own update.** An `append` in one branch of an `if`, followed by another update of `row` after the `if`, copies the list ([una#3026](https://github.com/una-lang/una/issues/3026)). In `neighbours` each branch updates `row` last.
- **Do not rely on taking the list out by hand.** Reading the list, storing `[]` in its slot, then appending and storing it back is linear in `una run`, but a built executable still copies the list. It is not a pattern.

When the keys are few and known, as the severities of a log, a `var` list per key avoids the map and the sort. On a machine with `una` 0.5.7, with 4 stops and n links (n = 8,000, 16,000 and 32,000), each doubling of n multiplied the time of `neighbours_direct` by 3 to 4 in a built executable, and the time of `neighbours` by less than 2 (0.014, 0.023 and 0.038 s against 0.049, 0.153 and 0.567 s). In-place update of such a list is planned, not shipped, and this page changes when it is.

### A priority queue: shortest travel times

Dijkstra's algorithm: the town with the least known travel time is settled next. A `PriorityQueue` built by `lowest_first()` gives it in O(log n).

`ita.una`

```una
ita routes
  version 0.1.0
  edition 0.5

run
  entry routes
  grants
    console
```

`src/routes.una`

```una
module routes

import std.collections (PriorityQueue, lowest_first)

pub kind Road
  to: Int
  minutes: Int in 0..1440

-- Dijkstra's algorithm with a binary heap: the shortest travel time from
-- `start` to each town, or -1 when no road leads there. A town may be pushed
-- once per road into it; a stale entry, whose time is above the best known,
-- is skipped when it comes out. O((towns + roads) log roads).
pub fastest_from(roads: List[List[Road]], start: Int) -> Array[Int]
  requires 0 <= start and start < roads.len
=
  var best = array_filled(length: roads.len, value: -1)
  var pending: PriorityQueue[Int, Int] = lowest_first()
  edit best.set(index: start, item: 0)
  edit pending.push(item: start, priority: 0)
  const pushes = roads.fold(initial: 1, step: fn(total, out) -> total + out.len)
  for step in 0..<pushes
    stop when pending.len == 0
    const next = edit pending.pop_ranked()
    when next
      is None -> unit
      is Some(entry) ->
        const town = entry.item
        if 0 <= town and town < best.len
          if entry.priority == best.get(index: town)
            for road in roads.at(index: town).or_else(default: [])
              const arrival = entry.priority + road.minutes
              if 0 <= road.to and road.to < best.len
                const known = best.get(index: road.to)
                if known == -1 or arrival < known
                  edit best.set(index: road.to, item: arrival)
                  edit pending.push(item: road.to, priority: arrival)
  best

pub main() -> Unit
  uses @console: Console[print]
=
  -- Five towns; roads are one way, and no road reaches town 4.
  const from_0 = [Road(to: 1, minutes: 40), Road(to: 2, minutes: 15)]
  const from_2 = [Road(to: 1, minutes: 20), Road(to: 3, minutes: 50)]
  const roads = [from_0, [Road(to: 3, minutes: 10)], from_2, [], [Road(to: 0, minutes: 5)]]
  @console.print("{fastest_from(roads, start: 0)}")
```

`una run` prints:

```text
array([0, 35, 15, 45, -1])
```

Town 1 is reached in 35 minutes through town 2, not in 40 by its direct road. A town is pushed again each time a shorter time to it is found; the older entry comes out later with a time above the best known, and `entry.priority == best.get(index: town)` skips it. Among equal priorities, `pop` gives the item pushed first, so the order of the pops is the same in every run.

### A matrix: a least-squares line, batch by batch

The line y = a + b x closest to a set of points solves the normal equations (Xᵀ X) c = Xᵀ y, where each row of X is 1 and an x. Xᵀ X is 2 by 2 whatever the number of points, so the program adds each batch's share into it in place and keeps no batch.

`ita.una`

```una
ita fit
  version 0.1.0
  edition 0.5

run
  entry fit
  grants
    console
```

`src/fit.una`

```una
module fit

-- A batch of observations: one row each, a column of ones and the measured x.
pub kind Design = Matrix[F64] where it.columns == 2

-- An intercept and a slope.
pub kind Line = Array[F64] where it.len == 2

pub kind Batch
  design: Design
  observed: Array[F64]

-- Least squares by the normal equations, gathered batch by batch: each batch
-- adds its X^T X and X^T y in place, so no batch is kept after it is read.
-- A batch of r rows costs O(r); the final 2 by 2 solve is O(1).
pub fit_line(batches: List[Batch]) -> Option[Line]
=
  var gram = matrix_filled(rows: 2, columns: 2, value: 0.0)
  var moment = array_filled(length: 2, value: 0.0)
  for batch in batches
    const design = batch.design
    if batch.observed.len == design.rows
      edit gram.add_product(of: design.transpose(), and: design)
      const xy = design.transpose().multiply_array(by: batch.observed)
      edit moment.add_scaled(x: xy, by: 1.0)
  when gram.solve_array(rhs: moment)
    is Some(line) -> Some(line)
    is None -> None

-- The sum of squared residuals of a fit: one inner product.
pub residual(batch: Batch, coefficients: Line) -> F64
  requires batch.observed.len == batch.design.rows
=
  const predicted = batch.design.multiply_array(by: coefficients)
  const misfit = batch.observed - predicted
  misfit.dot(with: misfit)

pub main() -> Unit
  uses @console: Console[print]
=
  -- A sensor read at x = 0 to 5, in two batches; y is close to 2 + 0.5 x.
  const early = matrix(rows: 3, columns: 2, elements: [1.0, 0.0, 1.0, 1.0, 1.0, 2.0])
  const late = matrix(rows: 3, columns: 2, elements: [1.0, 3.0, 1.0, 4.0, 1.0, 5.0])
  const first = Batch(design: early, observed: array([2.1, 2.4, 3.0]))
  const second = Batch(design: late, observed: array([3.6, 3.9, 4.5]))
  when fit_line([first, second])
    is Some(line) ->
      @console.print("intercept {line.get(index: 0)}, slope {line.get(index: 1)}")
      @console.print("residual of the first batch {residual(first, coefficients: line)}")
    is None -> @console.print("the points do not fix a line")
```

`una run` prints:

```text
intercept 2.028571428571429, slope 0.4885714285714285
residual of the first batch 0.01885714285714289
```

`add_product(of: a, and: b)` adds the product of `a` and `b` to its receiver, and `dot(with:)` is the inner product: the labels `and:` and `with:` exist from edition `0.5`. The kinds `Design` and `Line` state shapes in their `where` clauses, so the verifier proves that every product has matching shapes. The `when` in `fit_line` is needed: the verifier learns the length of the solution only where a `when` arm takes it out of its `Some`.

### A tensor: revenue by store

Units sold by store, week and product form a tensor of rank 3. `sum(axis: 1)` adds up the weeks and leaves a store-by-product tensor of rank 2, which `to_matrix()` views as a matrix.

`ita.una`

```una
ita sales
  version 0.1.0
  edition 0.5

run
  entry sales
  grants
    console
```

`src/sales.una`

```una
module sales

-- Units sold, by store, week and product: a tensor of rank 3, row-major.
-- Summing out the weeks leaves a store-by-product matrix; times the price of
-- each product, it gives each store's revenue.
-- O(stores * weeks * products) for the sum, O(stores * products) for the rest.
pub revenue(sold: Tensor[F64], prices: Array[F64]) -> Option[Array[F64]]
=
  if sold.rank == 3
    const totals = sold.sum(axis: 1).to_matrix()
    if totals.columns == prices.len
      Some(totals.multiply_array(by: prices))
    else
      None
  else
    None

-- Week-over-week change, element by element: `zip_map` takes the other
-- operand under the label `with`.
pub change(before: Array[F64], after: Array[F64]) -> Array[F64]
  requires before.len == after.len
=
  after.zip_map(with: before, each: fn(late, early) -> late - early)

pub main() -> Unit
  uses @console: Console[print]
=
  -- 2 stores, 2 weeks, 3 products.
  const sold = tensor(shape: [2, 2, 3],
    elements: [10.0, 4.0, 0.0, 12.0, 5.0, 1.0, 3.0, 9.0, 2.0, 2.0, 11.0, 4.0]
  )
  const prices = array([2.5, 4.0, 12.0])
  @console.print("store 1, week 2 against week 1: {change(array([10.0, 4.0, 0.0]), after: array([12.0, 5.0, 1.0]))}")
  when revenue(sold, prices: prices)
    is Some(by_store) -> @console.print("revenue by store {by_store}")
    is None -> @console.print("the shapes do not match")
```

`una run` prints:

```text
store 1, week 2 against week 1: array([2.0, 1.0, 1.0])
revenue by store array([103.0, 164.5])
```

## Edge cases

**`edit` is required on an update.** A call of a method that changes its receiver, without `edit`, is rejected, with the repair:

```una
-- edition 0.5
-- fails with U2020
module tally

import std.collections (HashMap, empty_hash_map)

pub tally(words: List[Text]) -> HashMap[Text, Int]
=
  var counts: HashMap[Text, Int] = empty_hash_map()
  for word in words
    counts.update(key: word, initial: 0, change: fn(n) -> n + 1)
  counts
```

**Hash tables have no `==`.** Two hash maps with the same entries, added in a different order, list them in a different order, so `==` on them would let the verifier prove false facts about their listings. `same_entries(as:)` compares them as sets of entries; `same_items(as:)` does the same for hash sets. A priority queue has no `==` either: compare its `items()`.

```una
-- edition 0.5
-- fails with U2001
module tally

import std.collections (HashMap)

pub unchanged(before: HashMap[Text, Int], after: HashMap[Text, Int]) -> Bool = before == after
```

**An ordered set needs ordered items.** A `Set`'s items and a `PriorityQueue`'s priorities must satisfy `Ord`, and a hash map's keys and a hash set's items `Eq`. A record does not satisfy `Ord`:

```una
-- edition 0.5
-- fails with U2025
module tally

import std.collections (Set)

pub kind Reading
  sensor: Text
  value: Int

pub sensors(readings: Set[Reading]) -> Int = readings.len
```

**A function named like a built-in method.** A method resolves ahead of a function of the same name, so a function `pop` whose first parameter is a `Queue` could never be called by method syntax. Edition `0.5` rejects it at its name. The same holds for a function `update` whose first parameter is a `Map`.

```una
-- edition 0.5
-- fails with U1002
module tally

import std.collections (Queue)

pub pop(line: Queue[Text]) -> Int = line.len
```

**An index out of range is refuted.** `get` and `set` on a dense value require the index in range, and the verifier proves it, or refutes it with a counterexample. Over `0..m.rows`, which includes `m.rows`, the last row is past the end:

```una
-- edition 0.5
-- fails with U5001
module tally

pub double(grid: Matrix[F64]) -> Matrix[F64]
=
  var m = grid
  for i in 0..m.rows
    for j in 0..<m.columns
      const x = m.get(row: i, column: j)
      edit m.set(row: i, column: j, item: x * 2.0)
  m
```

With `0..<m.rows` it checks: a loop that updates a dense value with `edit` methods keeps its shape, so the verifier knows `m.rows` and `m.columns` in the body.

**No `*` between two matrices.** For two square matrices, the matrix product and the product element by element are both well shaped, so `*` could mean either. The message names both repairs:

```una
-- edition 0.5
-- fails with U2001
module tally

pub product(a: Matrix[F64], b: Matrix[F64]) -> Matrix[F64]
  requires a.columns == b.rows
=
  a * b
```

**`with` and `and` stay keywords.** They are labels only right before the `:` of an argument. A parameter, or any other binding, named `with` or `and` is still an error:

```una
-- edition 0.5
-- fails with U0101
module tally

pub blend(base: Int, with: Int) -> Int = base + with
```

**The verifier forgets what a collection holds after a loop.** A loop that updates a collection of `std.collections` keeps no fact about it after the loop, and inside the body only the facts of each call hold. The examples above guard an index taken from a collection with `stop when` or `if` for this reason. A dense value is different: its shape is kept across the loop, as the previous case shows.

**A failing `change`.** `update` has the effects and the failures of its `change`. When `change` fails, the call fails with it, and the map keeps its value from before the call.

**Hash tables run in the interpreter only.** `una run` and `una test` run `HashMap` and `HashSet`; `una build` reports them as not supported until their native layout lands. The other types of this page run in both engines.

**Keyed hashing.** A run that can make a hash table reads a 128-bit key from the operating system's random source before `main`. If the host gives no random bytes, the run stops with U6009 before any effect. No hash or key is ever observable, and the listing order of a hash table depends only on the order of its updates.

**Sums of floats have a fixed order.** `sum`, `dot` and the products add their terms in a fixed blocked order, so every engine, on every target, gives the same bits, which may differ in the last digits from a left-to-right loop; write `fold` for that order. The lane width and block size of that order are constants of the language (ADR 0120, amendment of 2026-12-10).

## Diagnostics

- [U0101](../../../../crates/una-explain/explain/U0101.md): a `with:` or `and:` label before edition `0.5`, or `with` or `and` as the name of a binding.
- [U1001](../../../../crates/una-explain/explain/U1001.md): `import std.collections`, or `m.update(...)` on a `Map`, before edition `0.5`.
- [U1002](../../../../crates/una-explain/explain/U1002.md): a package function named like a built-in method of a collection, whose first parameter has that type.
- [U2001](../../../../crates/una-explain/explain/U2001.md): `==` on a hash map, a hash set or a priority queue; `*` or `/` between two dense values; a wrong argument.
- [U2020](../../../../crates/una-explain/explain/U2020.md): an update without `edit`, or `edit` on a read.
- [U2025](../../../../crates/una-explain/explain/U2025.md): a set's item or a priority that does not satisfy `Ord`, or a hash key that does not satisfy `Eq`.
- [U5001](../../../../crates/una-explain/explain/U5001.md): an index of a dense value, or the item of a bit set's `add`, that may be out of range.

## Edition

Everything on this page exists only in edition `0.5`, a preview, which a package names in `ita.una`. This page is the guide page of four entries of the edition ledger ([Edition](../../configure/package/edition.md)): `std.collections`, `Map.update`, `Array, Matrix and Tensor` and `with: and and: labels`. They were first planned for edition `0.4`, and moved to edition `0.5` before any release accepted them in `0.4`.

In edition `0.4`, `std.collections` is not a module, so its import is an error, with advice that names edition `0.5`:

```una
-- edition 0.4
-- fails with U1001
module tally

import std.collections (Stack)

pub depth(history: Stack[Text]) -> Int = history.len
```

In edition `0.4`, `with` and `and` are keywords everywhere, so a `with:` label is a syntax error:

```una
-- edition 0.4
-- fails with U0101
module tally

pub energy(signal: List[Int]) -> Int = signal.dot(with: signal)
```

Before edition `0.5`, `Array` is only the variant `Json.Array`, and `Matrix` and `Tensor` are ordinary names. A package raised from `0.4` to `0.5` keeps its results, except for a function named like a built-in method of a collection, or a function `update` whose first parameter is a `Map`: both become U1002.

The accumulation order of the sums and products is settled: 32 lanes for a sum of `F64` and blocks of 64 terms for every inner product (ADR 0120, amendment of 2026-12-10). The entries `sum`, `dot` and `matrix kernels` of the ledger have no unsettled point. `una report` lists the constructs of the ledger that a package uses.

## Normative source

- `spec/28 §1`: keyed hashing; `spec/28 §2`: the module and its names; `spec/28 §3`: constraints and equality; `spec/28 §4`: printing and labels.
- `spec/28 §5`: `Stack` and `Queue`; `spec/28 §6`: `Set`; `spec/28 §7`: `HashMap` and `HashSet`; `spec/28 §8`: `PriorityQueue`; `spec/28 §9`: `BitSet`; `spec/28 §10`: conversions; `spec/28 §11`: verification.
- `spec/21 §2`: `Map.update`.
- `spec/29 §17`: `Array`, `Matrix`, `Tensor` and `Lu`, their kernels, verification and information flow.
- `spec/13 §7`: editions, and the advice of edition `0.4`.
- `spec/01`: `with` and `and`, keywords that are labels right before `:` in edition `0.5`.
- Decision records: ADR 0119 (collections, and the ledger entries `std.collections` and `Map.update`), ADR 0120 (the numeric foundation, and the entries `Array, Matrix and Tensor` and `with: and and: labels`), ADR 0139 (the move to edition `0.5`), ADR 0121 rule 5 (unsettled points).
- Reference examples: `docs/std/examples/builtin/update`, `docs/std/examples/prelude/array`, `docs/std/examples/prelude/matrix`, `docs/std/examples/prelude/tensor`.
