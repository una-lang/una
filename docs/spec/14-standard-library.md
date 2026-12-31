# 14. Standard library

Status: Normative. Introduced in v0.1; current for the release that serves it; later additions are marked inline by version or edition. The standard library is part of the Trusted zone. Everything not listed here does not exist in v0.1. This chapter covers the prelude, `std.host` and `std.testing`; the other standard modules are specified with their constructs: `std.time` and `std.drive` in `spec/26 §2` (edition `0.4`), `std.limit` in `spec/27 §10` (edition `0.4`), and `std.collections` in `spec/28 §2` (edition `0.5`, a preview).

(v0.5, ADR 0137.) **Binding words.** In edition `0.5`, a binding of the surface language that this chapter writes `let` is written `const`, and one it writes `let edit` is written `var` (`spec/02 §6`, `spec/17 §2`); the rules are unchanged: a call with effects is bound with `const` before it is given. A Core `let` (`spec/09`) stays. Its Una blocks of edition `0.5` start with the line `-- edition 0.5` and use these words; its other blocks keep the words of their editions.

## 1. Prelude

The prelude is imported into every module.

**Types:** `Int`, `Nat`, `Bool`, `Text`, `Unit`, `List[T]`, `Option[T]` (`Some(value)`, `None`), `Result[T, E]` (`Ok(value)`, `Err(failure)`), `Hashed`.

**Functions.** All are pure and cannot fail. Contracts shown are part of their signatures and are used as hypotheses by callers.

| Signature | Contract |
| --- | --- |
| `abs(x: Int) -> Int` | `ensures result >= 0 and (result == x or result == -x)` |
| `min(a: Int, b: Int) -> Int` | `ensures result <= a and result <= b and (result == a or result == b)` |
| `max(a: Int, b: Int) -> Int` | `ensures result >= a and result >= b and (result == a or result == b)` |
| `is_digits(t: Text) -> Bool` | none (use inside opaque predicates) |
| `starts_with(t: Text, prefix: Text) -> Bool` | none |
| `trim(t: Text) -> Text` | `ensures result.len <= t.len` |
| `to_int(t: Text) -> Option[Int]` | none |
| `is_empty[T](xs: List[T]) -> Bool` | `ensures result == (xs.len == 0)` |
| `first[T](xs: List[T]) -> Option[T]` | `ensures (result is None) == (xs.len == 0)` |
| `at[T](xs: List[T], index: Int) -> Option[T]` | `ensures (result is None) == (index < 0 or index >= xs.len)` |
| `append[T](xs: List[T], item: T) -> List[T]` | `ensures result.len == xs.len + 1` |
| `contains[T](xs: List[T], item: T) -> Bool` | none |
| `map[T, U](xs: List[T], each: fn(T) -> U) -> List[U]` | `ensures result.len == xs.len` |
| `filter[T](xs: List[T], keep: fn(T) -> Bool) -> List[T]` | `ensures result.len <= xs.len` |
| `first_where[T](xs: List[T], keep: fn(T) -> Bool) -> Option[T]` | none |
| `fold[T, U](xs: List[T], initial: U, step: fn(U, T) -> U) -> U` | none |
| `sum(xs: List[Int]) -> Int` | none |
| `is_some[T](o: Option[T]) -> Bool` | `ensures result == (o is Some)` |
| `or_else[T](o: Option[T], default: T) -> T` | none |
| `is_ok[T, E](r: Result[T, E]) -> Bool` | `ensures result == (r is Ok)` |

Higher-order prelude functions accept only pure, non-failing lambdas in v0.1 (effect polymorphism is deferred).

(v0.2, ADR 0062.) In edition `0.2`, `map`, `filter`, `fold` and `first_where` declare `uses of` and `fails of` their function parameter (`each`, `keep`, `step`), so they take effectful and failing functions.
- They call it left to right, once per element, except that `first_where` stops at the first accepted element.
- They stop at the first failure. Effects already performed stay performed (`spec/11 §5`).
- Their `ensures` hold on success. The program counter of the function's body is that of `spec/07 §7` rule 9.

(v0.2, ADR 0066.) In edition `0.2`, `min`, `max`, `contains` and `sum` are generic over constrained types, and the prelude gains `sort` (`spec/20 §6`). `abs` stays `Int`-only.

(v0.2, ADR 0069.) In edition `0.2`, the prelude gains `empty_map()` and the kind `Entry[K, V]`; the operations of a map are built-in methods of the receiver (`spec/21 §2`).

(v0.2, ADR 0070.) In edition `0.2`, the prelude gains the text functions of `spec/22 §2` and the kind `ParseError` (`spec/22 §4`).

(v0.2, ADR 0073.) In edition `0.2`, the prelude gains the kinds `Json`, `JsonNumber` and `JsonError`, the predicate `is_json_number`, and the functions `parse_json`, `to_json` and `quote_json` (`spec/23`).

(v0.2, ADR 0056.) The prelude gains `set[T](edit xs: List[T], index: Int, item: T) -> Unit`, with `requires 0 <= index and index < xs.len` and `ensures xs.len == old(xs).len` (`spec/17 §8`).

(v0.2, ADR 0057.) The conversions, wrapping, saturating and bit operations of fixed-width integers are built-in methods resolved by the receiver, not prelude functions (`spec/18 §4`, `§5`). `to_int` on `Text` keeps the meaning above.

**Result labels** (ADR 0038 D3, ADR 0051). The parameters of these functions that are not functions accept arguments of any label, and their results carry those labels as follows (`spec/07 §7` rule 8):

- **Structural functions** label each position of the result with what it holds. The element and accumulator positions carry the labels of their type variables, which every argument they come from joins (`spec/07 §7` rule 1). The top label is the top label of what decides the result's shape, so the labels of element values the function does not read never reach it:
  - `append`, `first` and `is_empty`: the top label of `xs`;
  - `at`: the top label of `xs` and every label of `index`;
  - `is_some`: the top label of `o`; `is_ok`: the top label of `r`;
  - `map`: the top labels of `xs` and `each`; `fold`: the label of the accumulator type, joined with the top labels of `xs` and `step`;
  - `filter` and `first_where`: the top labels of `xs` and `keep`, and the label of `keep`'s declared result. A predicate's result flows into that declared `Bool`, so a predicate over labeled element values is rejected there (U4001).
    (v0.2, ADR 0067.) In edition `0.2`, the predicate's result is not checked against `Bool`'s label: its label, symbolic labels included, joins the top label of the result instead, since which elements remain, or which one is found, depends on it. `first_where` calls `keep` only up to the first accepted element, so a predicate with effects or failures whose result is labeled is U4002 there (`spec/07 §3` rule 4).
  `.len` takes the top label of its operand (`spec/07 §7` rule 3).
- **The other functions** read element or argument values, and their result is labeled with the join of every label of their arguments, element types included: `contains`, `sum`, `or_else`, `min`, `max`, `abs` and the text functions `is_digits`, `starts_with`, `trim` and `to_int`. (v0.3, ADR 0114.) In edition `0.3`, so do `parse_f64`, `f64_from_bits`, `as_f64` and `json_number` (`spec/29`), and the failure of `parse_f64`, as `parse_int`'s.
- (v0.4, ADR 0073 J5 as amended on 2026-11-09, accepted on 2026-11-10.) **The variant constructors of `Json`**, `Boolean`, `Number`, `Decimal`, `Str`, `Array` and `Object`, label their result's top with the join of every label of their arguments, element types included; the positions of `Json` stay `public` (`spec/23 §5` rule 2).

An argument also flows into its parameter's type once the call's type parameters are solved (`spec/07 §7` rule 2). The labels of data join, so they never fail that flow; an argument of an invariant parameter of a kind (ADR 0046) needs equal labels, whatever the order of the arguments, and is U4001 at the argument otherwise. So `or_else` of an `Option[Feed[Int]]` with a default of type `Feed[secret Int]`, where `Feed[T]` has a field `get: fn() -> T`, is U4001 at the default. The methods of `spec/21` and `spec/28` that store an item or a value follow the same rule.

The native implementations declare these labels explicitly.

Text works on Unicode scalar values: `.len` counts them; `is_digits` holds when every character is an ASCII digit, so it holds of the empty text; `trim` removes Unicode whitespace at both ends; `to_int` reads an optional `-` followed by ASCII digits; `starts_with` compares scalar values; `contains` and `==` are structural; `Text` orders by scalar values (ADR 0032).

**What the functions compute** (#692). Beyond their contracts, the prelude's functions compute the following, in the interpreter and in the native backend alike (`spec/16 §5`). Positions in a list count from 0.

- `first(xs)` is `Some` of the element at position 0, and `None` when `xs` is empty.
- `at(xs, index)` is `Some` of the element at position `index`, and `None` when `index` is negative or at least `xs.len`. It never fails.
- `append(xs, item)` is `xs` with `item` added after its last element.
- `map(xs, each)` is the list of `each(x)` for each element `x` of `xs`, in the order of `xs`.
- `filter(xs, keep)` is the list of the elements `x` of `xs` for which `keep(x)` is `true`, in the order of `xs`.
- `first_where(xs, keep)` is `Some` of the first element `x` of `xs` for which `keep(x)` is `true`, and `None` when there is none. `keep` is not called on the elements after that one.
- `fold(xs, initial, step)` starts from `initial` and, for each element `x` of `xs` from first to last, replaces the accumulator `acc` by `step(acc, x)`. The result is the last accumulator, so `initial` when `xs` is empty.
- `map`, `filter`, `first_where` and `fold` call their function parameter on the elements from first to last, at most once per element: `first_where` stops after the first element it accepts, and in edition `0.2` and later each stops at the first failure of its function (§1).
- `sum(xs)` is the exact sum of the elements as an `Int`, and `0` when `xs` is empty. `Int` has no bound, so the sum never overflows. Edition `0.2` keeps this meaning for its generic `sum` (`spec/20 §6` rule 1).
- `or_else(o, default)` is the value `v` when `o` is `Some(v)`, and `default` when `o` is `None`. `default` is an argument like any other, a value by the time of the call whatever `o` is (`spec/11 §4`); a call with effects is bound with `let` before it is given (U3013).
- `to_int(t)` is `Some(n)` when `t` is an optional `-` followed by one or more ASCII digits, leading zeros allowed, where `n` is the integer they write (`"-0"` is `0`). It is `None` for any other text, among them the empty text, `"-"`, a leading `+`, whitespace and digits outside ASCII. (Security fix, 2026-10-18, #914, in every edition.) A text of more than 4300 digits, the sign excluded and leading zeros included, is `None`, the bound of `parse_int` (`spec/22 §4`) and of a JSON integer (`spec/23 §3`): converting d digits takes more than linear time, O(d²) up to the bound and O(M(d) log d) beyond, so a longer text is refused before any conversion, and the work a text asks for stays linear in its length (the reason restated 2026-11-26, #1223). Writing has no such bound (`spec/11 §7`).
- (ADR 0132.) Each function's time and space are bounded as §5 states.

The prelude's types mean:

- `Nat` is `Int where it >= 0` (`spec/03 §1`): an `Int` flows into `Nat` where the bound is proved (`spec/03 §2` rule 2).
- `Option[T]` is either `Some(value)`, which holds one value of `T`, or `None`, which holds none.
- `Result[T, E]` is either `Ok(value)`, which holds the success value of `T`, or `Err(failure)`, which holds the failure of `E`.

## 2. Built-in operations

`.len` on `Text` and `List`, arithmetic, comparisons, equality and text interpolation are built in (`spec/09 §2`). `Hashed` supports only `==` and `!=`; it cannot be interpolated or converted to `Text` (U2001).

## 3. Host capabilities (part of the prelude)

The host capabilities are declared in the module `std.host` and are in scope in every module through the prelude (`spec/10 §11` rule 8). A module MAY also import them, with their failure kinds, from `std.host` (`spec/10 §11` rule 10).

| Capability | Operation | Fails | Accepts | Notes |
| --- | --- | --- | --- | --- |
| `Console` | `print(line: Text) -> Unit` | | `public` | Writes the line and a newline to stdout |
| `Clock` | `now() -> Int` | | `public` | Milliseconds since the Unix epoch |
| `Env` | `get(name: Text) -> Option[internal Text]` | | `public` | Reads a process environment variable; `None`, with no lookup, for an empty name or one that holds `=` or NUL |
| `Files` | `read(path: Text) -> internal Text` | `FileError` | `public` | Path relative to the grant prefix |
| `Files` | `write(path: Text, content: Text) -> Unit` | `FileError` | `internal` | Path relative to the grant prefix |
| `Keys` | `hmac(key_name: Text, data: Text) -> internal Hashed` | `KeyError` | `public` for `key_name`, any label for `data` | HMAC-SHA-256 with a named key; the result carries the label of `data` |

```una
-- edition 0.5
kind FileError = NotFound | Denied | Io
kind KeyError = | UnknownKey
```

- `Files` resolves a path against the prefix fixed by the grant (ADR 0038 D9):
  1. **Normalize without following links.** An absolute path, and a `..` segment that leaves the prefix, fail with `Denied`. So does a path that names the prefix itself, which has no final component once normalized (the empty path, `.`, `a/..`): there is no file to read or write (D-133).
  2. **Resolve intermediate components.** Every intermediate directory is resolved with its symbolic links followed, and the resolved directory MUST lie inside the canonical grant prefix (`Denied` otherwise). When the resolution finds that an intermediate directory, the grant prefix included, does not exist, the operation fails with `NotFound` (with `Io` where a component of it is not a directory): the confinement decides this answer, and the operation MUST NOT give the operating system a path, so the answer does not depend on the host's limits on the links or the length of a path. The answer is decided when the directory is found missing: a directory created after that does not turn it into a success (rule 4). An intermediate directory, or a grant prefix, that does not resolve for any other reason fails the operation with `Denied`, and the operation gives the operating system no path either: a dangling symbolic link, a host limit on the links or the length of a path reached while resolving it, or a directory that may not be searched. The dangling symbolic link meant here is the intermediate directory or the grant prefix itself: a grant prefix whose path passes through a dangling symbolic link above it does not exist, and the operation fails with `NotFound`. Only when every intermediate directory resolves inside the canonical grant prefix is the operation given a path, the canonical form of the last directory joined with the final component (rule 3); a final component that does not exist there is left to the operation, so a read fails with `NotFound` and a write creates the file.
  3. **Never follow the final component.** The final component is opened without following a link: if it is a symbolic link, dangling or not, the operation fails with `Denied`. A write never creates a file through a link.
  4. **Races are out of the model.** A race between the check and the use of a path is outside the v0.1 model, since the interpreter is single-threaded and host capabilities are trusted; the build report lists it (`spec/13 §6`). (v0.2, ADR 0065.) Concurrent tasks may also operate on one path in any order (`spec/19 §3`), and the native runtime's host capabilities are safe to call from several tasks at once (`spec/19 §8`).
  5. **Hard links are out of the model.** A hard link inside the grant to a file outside it is an ordinary directory entry, so `Files` reads and writes it. Hard links are outside the v0.1 model, as races are: `Files` has no operation that creates a link, so only someone with other access to the granted directory can plant one, and the build report lists them (`spec/13 §6`, ADR 0048).
  6. **Resource limits are out of the model** (ADR 0086). A write can fail on what the environment sets: a full disk (`ENOSPC`), a quota, or a file size limit (`EFBIG`). Such a failure can depend on the length of the content, so it is outside the model, as races and hard links are.
  7. **Other processes are out of the model** (ADR 0086). Another process, a server on the same machine included, can change the granted directory between two operations of the run. The model treats the file system and the servers as separate, as races are outside it.
- `Keys` loads keys from the file given in the grant (`--grant keys:./keys.toml`, a table of `name = "<base64>"`). Key material never enters Una values.
- **Labels of `Keys.hmac`** (ADR 0039). The result of `@k.hmac(key_name: n, data: d)` is labeled `internal ⊔ ℓ*(d)`, where `ℓ*(d)` joins every label of the type of `d`; lowering it below that label needs a policy (`spec/07 §5`). `key_name` accepts only `public`, so a labeled key name, or a call under a raised program counter, is U4003, and a failure of `hmac` depends only on public data. `data` accepts every label. A user handler of `Keys` is checked against the worst caller (`spec/07 §7` rule 4): its `key_name` parameter is `public`, its `data` parameter carries every label, and its result may carry the label of `data`. (ADR 0039 amendment of 2026-12-10, accepted, #2865.) Its result MUST lie within `internal ⊔ ℓ(data)`, where `ℓ(data)` is a symbolic label that stands for every label a caller may pass, below a declared label only where `⊤` is, as a type parameter's (`spec/07 §7` rule 8): an answer that depends on the handler's own parameters, or on an answer it receives, labeled above that is U4001 at the answer, since the call site labels the result from `data` alone and a handler cannot lower a label (`spec/05 §3` rule 6). Whether it fails is bounded already: a `fail`, or a failure passed on, under a program counter above `public` is U4002, so the failure stays decided by public data. An analysis that drops a type parameter's label because the callers of its function count it drops `ℓ(data)` only where the operation's caller counts the concrete label of `data` in the same `within` or task. The task-switch check of `spec/27 §8` rule 5 at a generic call has no such count, so `ℓ(data)` counts as `⊤` there.
- **Labels of `Clock` readings** (ADR 0116 amendment of 2026-11-09, accepted, #898). In edition `0.4`, the result of `Clock.now` at a site is labeled with the timing label of the code that ran before it: `τ⁰` of the body of every ancestor of the site in the call graph, joined with `τ_conc` at it, `L_res`, and in a driven package `τ⁰` of `init`, `step` and `on_stop`, by the ancestors' rule of `spec/27 §9` rule 5. The reading then flows by the rules of `spec/07`: a `public` sink refuses one above `public` (U4003), and no release of timing is added. Its event in a run's trace is redacted at that label, and the report's `information.timing` list names each reading above `public`. The checker computes the label in the probe of `spec/27 §5` rule 8 and confirms it after checking (U8001 otherwise). In a package that performs an operation of `HttpServer` or has a `serve` section, every reading joins `L_srv` (`spec/31 §1` rule 5 item 7, §7 rule 3 item 6), which is `internal` when the code after the hand-off sites and the tasks beside them work on `public` and `internal` data, and higher otherwise. A reading in a handler's operation is `⊤`: no function holds it, so the ancestors' term is `⊤`, and so is its `τ_conc` (ADR 0116 amendment of 2026-12-04, item 3; `spec/27 §9` rule 5). The handler's node, which a request there takes, is not used for a reading. So a handler of `Clock` cannot forward the host's clock (U4001 at its answer). A reading that a policy's `via` function reaches, in its body or in what it calls, is U4001 when its label is above `public` (`spec/07 §5` rule 7), since no label is checked there. Editions `0.1` to `0.3` keep the reading unlabeled, with timing out of model (`spec/07 §1`).
- **Labels of failures** (v0.2). Whether a host operation fails, and how, is labeled by the arguments that decide it (`spec/07 §7` rule 4): the path of `Files.read` and `Files.write`, not the content; the key name of `Keys.hmac`, not the data; for `Http`, `spec/24 §5` rule 3. `Files.write` accepts an `internal` path, so its failure is then `internal`: `attempt` gives an `internal` `Result`, and `if error pass` is U4002. The other paths and key names are `public`, and so are their failures, except that every `Files` failure also carries the package's file-state label: the labels that decide where the package's writes land and whether they run (S-14, ADR 0085, `spec/07 §7` rule 4). `Files` has two operations, `read` and `write`, and both carry it.
- **Host text** (ADR 0086, S-16). `Files.read` and `Env.get` make a `Text` from bytes the program does not control. When those bytes are not valid UTF-8, the run aborts with U6005 at the operation: `Files.read` does not fail with `Io`, and `Env.get` does not return `None`. Their content is `internal`, so it cannot decide a failure or an `Option` tag that a `public` branch sees; an abort is outside the noninterference model (`spec/07 §1`). Valid UTF-8 is read unchanged. In a task, the abort stops the task and its block reports it, as U6004 does.
- User code MAY write handlers for host capabilities (for example, a fake `Keys` in examples). Host implementations are used by `una run` and by the executables of `una build`. A call of a policy whose `via` uses a capability is rejected with U4009 when the package names a handler of that capability outside the handler's declaration and the package's examples and tests (`spec/07 §5` rule 8).

(v0.2, ADR 0074.) In edition `0.2`, `std.host` also declares the capability `Http` and the kinds `Header`, `Response` and `HttpError` (`spec/24`).

(v0.4, ADR 0123.) In edition `0.4`, `std.host` also declares the capability `HttpServer`, the kinds `Method`, `Param`, `Request`, `Exchange`, `Status`, `Reply` and `ServeError`, and the opaque type `ReplyRight` (`spec/31 §1`). Unlike the other host capabilities, the prelude does not put these names in scope: a module imports them from `std.host`, and an import of one is never redundant (`spec/10 §11` rule 10).

## 4. `std.testing`

Usable only in test code (ADR 0028, ADR 0043):

1. A function of `std.testing` is called only in example lines and in the operation bodies of handlers that are installed only by `given` lines of examples (tests, written `test` in edition `0.3`, `spec/08 §2`, ADR 0105; the messages name them by the edition's word). A call outside a handler operation body or an example is U3015.
2. A handler whose operation bodies use `std.testing` and that is installed by a `with` binding is U3015 at the `with` binding, with the use of `std.testing` as a related span.
3. A function of `std.testing` used as a value, not called, is U3015 everywhere, in handler bodies and examples included.

| Signature | Purpose |
| --- | --- |
| `fake_hash(seed: Int) -> internal Hashed` | Deterministic `Hashed` value for tests; equal seeds give equal values |
| `elapse(d: Int of Millisecond) -> Unit`, `requires d >= 0` | (Edition 0.4, ADR 0116 rule 19.) Moves the test's virtual clock forward by `d` at once, without waiting (`spec/26 §8`) |
| `test_request(method: Method, target: Text, body: Text) -> Request`, `fails TestRequestError` | (Edition 0.4, ADR 0123 rule 21.) The request the host would read for `method`, `target` and `body`, with the header `host: test`; `Refused` where the host would answer `400` (`spec/31 §8`) |
| `test_exchange(request: Request) -> Exchange` | (Edition 0.4, ADR 0123 rule 21.) An exchange of `request` with a fresh reply right (`spec/31 §8`) |

(Edition 0.4, ADR 0123 rule 21.) `std.testing` also declares `pub kind TestRequestError = | Refused`.

## 5. Costs

(ADR 0132, in every edition.) Each operation of the standard library has a stated cost: an upper bound on the time of one call and on the extra space it allocates, its result included, in the sizes of its arguments. A bound holds in the interpreter and in native code alike (`spec/16 §5`); constant factors are not part of it. A bound states what each engine MUST achieve: an engine that misses one has a defect, never a different specification.

**The model.**

1. **Steps.** One step is a constant amount of work: an instruction, a reference-count update, an allocation of a bounded size, a check of the memory budget (`spec/11 §7`), which adds O(1) per allocation and changes no bound.
2. **Sizes.** n is the length of a list `xs`, the number of entries of a map or the items of a collection, and for a `BitSet` its size; b is the length of a text `t` in UTF-8 bytes, and m the length in bytes of the other text argument, as in `spec/22 §2`, or the items of the other collection of a set operation, as in `spec/28`; d is the number of 64-bit limbs of an `Int` or of a decimal's coefficient, 1 for one that fits a machine word; \|k\| is the size of a key or an item of a hash table (`spec/28 §1`); result is the size of the result, in UTF-8 bytes for a text. s(x), the size of a value x, is 1 for a value of a fixed size (`Bool`, `Unit`, a fixed-width integer, `F64`, `F32`, a variant without fields), d for an `Int`, b for a `Text`, and one plus the sizes of its parts for a value with parts; size(xs) is n plus the sizes of the elements of `xs`. A row defines any other symbol it uses.
3. **Passing values.** An argument or a result is passed by reference, in O(1), except an `Int`, which an engine MAY copy to read or return, in O(d). Every bound includes that cost.
4. **Comparisons.** `==` and the order of `spec/03 §1` on two values x and y take O(min(s(x), s(y))) steps. A bound counted in comparisons multiplies by that cost.
5. **Function parameters.** For `map`, `filter`, `first_where`, `fold` and the `update` of a map, a bound counts the calls of the function parameter; each call costs what its body costs.
6. **Held once and given up.** An update of a value that no other binding holds, or that the caller gives up at the call, its last use, happens in place (`spec/16 §4` rule 7, `spec/17 §7` rule 3, ADR 0072); otherwise the value is copied first, in O(n). The table gives both bounds.
7. **Amortized and expected.** A bound is for the worst case of one call unless it says otherwise. An **amortized** bound holds for the total of any sequence of k calls on one value, divided by k. An **expected** bound holds on average over the hashing key of a table (`spec/28 §1`), for every input, and applies to `HashMap` and `HashSet` only.
8. **Host calls.** An operation of a host capability is counted in the time and space it spends on the program's side, and in host calls (a request to the operating system or the network). The time the host takes for a call is outside the model. Each operation also records one trace event (`spec/11 §5`), in O(the size of its arguments and outcome). An operation that a user handler serves costs what the handler's body costs.

**The cost table.** Every public operation of the standard library has exactly one row in the tables of this section headed `| Operation | Cost | Space |`, and every row names one. The operations are the functions and predicates of the prelude and of `std.testing`, the operations of the host capabilities, and the built-in methods on each receiver type: the items that `docs/std/listing.json` and `docs/std/builtins.json` list from the checker's own sources. They are also the functions, handlers and capability operations that an import of `std.time`, `std.drive`, `std.limit` or `std.collections` reaches, and the methods, conversions and shape fields of the numeric types of `spec/29`, as the checker resolves them by their receiver (ADR 0132 rule 13). A kind, its constructors and a constant are values, not operations. The rows have a fixed form, so that a tool can read them (ADR 0132 rule 23):

- The first cell is one code span, the operation's name: `name` for a function of the prelude, `module.name` for a function or a handler of another module (`std.testing.elapse`, `std.limit.limiter`), `Capability.op` for an operation of a host capability (`Files.read`), and `Receiver.name` for a built-in method or a method, conversion or shape field of a numeric type, `Receiver` being the receiver's type without its type arguments (`Map.has`, `Decimal.rescale`), `F` for every fixed-width integer type (`spec/18`).
- The cost and the space are each one or more clauses separated by `; `. Each clause starts with a bound, `O(...)`, `amortized O(...)`, `expected O(...)` or `expected amortized O(...)`, and what follows the bound in the clause says when it holds or what it counts (`comparisons`, `when xs is held once`). A `|` inside a cell is written `\|`.

The prelude: lists, options and maps (§1, `spec/17 §8`, `spec/20 §6`, `spec/21 §2`).

| Operation | Cost | Space |
| --- | --- | --- |
| `abs` | O(d) | O(d) |
| `min` | O(1) comparisons | O(1) |
| `max` | O(1) comparisons | O(1) |
| `is_empty` | O(1) | O(1) |
| `first` | O(1) | O(1) |
| `at` | O(1) | O(1) |
| `append` | amortized O(1) when `xs` is held once or given up at the call, through any number of call levels (ADR 0072, ADR 0107); O(n) otherwise | amortized O(1) when `xs` is held once or given up at the call; O(n) otherwise |
| `set` | O(1) when `xs` is held once (ADR 0107); O(n) otherwise | O(1) when `xs` is held once; O(n) otherwise |
| `contains` | O(size(xs)), stopping at the first element equal to `item` | O(1) |
| `map` | O(n) and n calls of `each` | O(n) |
| `filter` | O(n) and n calls of `keep` | O(n) |
| `first_where` | O(n) and at most n calls of `keep`, stopping at the first element it accepts | O(1) |
| `fold` | O(n) and n calls of `step` | O(1) beyond the accumulator |
| `sum` | O(size(xs)) | O(d), d the limbs of the result |
| `sort` | O(n log n) comparisons; O(n) comparisons when `xs` is already in order | O(n) |
| `is_some` | O(1) | O(1) |
| `is_ok` | O(1) | O(1) |
| `or_else` | O(1) | O(1) |
| `empty_map` | O(1) | O(1) |

**Sources of the rows above.** Each cost is stated by the accepted ADR it names, and §5 adopts it (ADR 0132 rule 10). The cells of the table are the text the standard library reference quotes, so a row carries no citation of its own.

| Operations | Source |
| --- | --- |
| `append` | ADR 0072 (amortized O(1) through any number of call levels) and ADR 0107 (a list's index, `set` and append; a copy O(n) when the list is shared) |
| `set` | ADR 0107 |
| `empty_map` | ADR 0132 rule 10 (the map's own bounds are `spec/21 §5` rule 2, from ADR 0069) |
| `contains`, `sum`, `sort`, `min`, `max` | ADR 0132 rule 10; their generic forms of edition `0.2` are ADR 0066's |
| `map`, `filter`, `first_where`, `fold` | ADR 0132 rule 10; the calls of the function parameter are counted as ADR 0062 defines them |
| `abs`, `is_empty`, `first`, `at`, `is_some`, `is_ok`, `or_else` | ADR 0132 rule 10 |

The prelude: text (§1, `spec/22 §2`, whose times come from ADR 0070).

| Operation | Cost | Space |
| --- | --- | --- |
| `is_digits` | O(b) | O(1) |
| `starts_with` | O(m), m the bytes of `prefix` | O(1) |
| `trim` | O(b) | O(b) |
| `to_int` | O(b), a text of more than 4300 digits being refused before any conversion (§1) | O(b) |
| `split` | O(b + m) | O(b) |
| `join` | O(result) | O(result) |
| `ends_with` | O(m) | O(1) |
| `contains_text` | O(b + m) | O(1) |
| `find` | O(b + m) | O(1) |
| `replace` | O(b + m + result) | O(result) |
| `slice` | O(result) once the text has its index of positions (`spec/22 §6` rule 1); O(b) for the first call that builds it | O(result) |
| `to_upper` | O(b) | O(b) |
| `to_lower` | O(b) | O(b) |
| `chars` | O(b) | O(b) |
| `bytes` | O(b) | O(b) |
| `parse_int` | O(b) | O(b) |
| `trim_start` | O(result + trimmed), trimmed the bytes of white space removed | O(result) |
| `trim_end` | O(result + trimmed), trimmed the bytes of white space removed | O(result) |

**Sources of the text rows.** `split`, `join`, `ends_with`, `contains_text`, `find`, `replace`, `slice`, `to_upper`, `to_lower`, `chars`, `bytes`, `parse_int`, `trim_start` and `trim_end`: ADR 0070. `is_digits`, `starts_with`, `trim` and `to_int`: ADR 0132 rule 10; the 4300-digit refusal of `to_int` is §1.

The prelude: JSON and numbers (`spec/23 §6`, `spec/29`).

| Operation | Cost | Space |
| --- | --- | --- |
| `parse_json` | O(n + Σ k log k), n the scalar values of `t` and k the keys of each object; O(n) when the keys of every object are in order | O(n) |
| `to_json` | O(n), n the scalar values of the result, beyond its numbers; O(M(d) log d) for each `Number` of d digits, M(d) the cost of a product of two d-digit integers | O(n) |
| `quote_json` | O(b) | O(b), at most 6b + 2 bytes |
| `is_json_number` | O(b) | O(1) |
| `nan` | O(1) | O(1) |
| `infinity` | O(1) | O(1) |
| `f64_from_bits` | O(1) | O(1) |
| `parse_f64` | O(b) | O(1) |
| `as_f64` | O(d) for a `Number` of d limbs; O(b) for a `Decimal` of b bytes | O(1) |
| `json_number` | O(1) | O(1) |
| `f32_from_bits` | O(1) | O(1) |
| `parse_f32` | O(b) | O(1) |
| `parse_decimal` | O(b + d²), d the limbs of the coefficient, a coefficient of more than 4,300 digits being refused in O(b) (`spec/29 §16` rule 6) | O(d) |
| `as_decimal` | O(d) for a `Number`, as `widen`; O(b + d²) for a `Decimal` of b bytes, as `parse_decimal` | O(d) |
| `json_decimal` | O(d²) | O(d) |
| `array` | O(n) | O(n) |
| `array_filled` | O(n), n the `length` | O(n) |
| `matrix` | O(r · c), r the `rows` and c the `columns` | O(r · c) |
| `matrix_filled` | O(r · c), r the `rows` and c the `columns` | O(r · c) |
| `matrix_diagonal` | O(n²), n the length of `values` | O(n²) |
| `tensor` | O(r + n), r the rank and n the elements | O(r + n) |
| `tensor_filled` | O(r + n), r the rank and n the elements | O(r + n) |

`std.testing` (§4, `spec/31 §8`).

| Operation | Cost | Space |
| --- | --- | --- |
| `std.testing.fake_hash` | O(d) | O(d), the result 32 bytes |
| `std.testing.elapse` | O(1), a deadline it passes being found by what waits on it | O(1) |
| `std.testing.test_request` | O(t + b), t the bytes of `target` and b those of `body` | O(t + b) |
| `std.testing.test_exchange` | O(1) | O(1) |

The host capabilities (§3, `spec/24`, `spec/31`), with g the grants of the capability that allow the operation, c the components of a path once §3 normalizes it, and p its bytes. A path whose located resolution and the canonicalization of its prefix disagree (a spelling in another letter case on a file system that ignores case, or a limit of the host) is resolved prefix by prefix, in O(c²) lookups for each grant, which the host's limit on the length of a path bounds.

| Operation | Cost | Space |
| --- | --- | --- |
| `Console.print` | O(b) and one write of b + 1 bytes to standard output | O(b) |
| `Clock.now` | O(1) and one read of the clock, none under virtual time (`spec/26 §8`) | O(1) |
| `Env.get` | O(m + r) and one lookup of the variable, m the bytes of `name` and r those of its value; O(m) and no host call for a name that is empty or holds `=` or NUL | O(r) |
| `Files.read` | O(g · p) and O(g · c) lookups of directory entries, then one read of the file; O(r) for its r bytes and their UTF-8 check | O(p + r) |
| `Files.write` | O(g · p) and O(g · c) lookups of directory entries, then one write; O(b) for the b bytes of `content` | O(p + b) |
| `Keys.hmac` | O(q log K + b), q the bytes of `key_name`, K the keys of the grant and b the bytes of `data`, with no host call, the keys being read once, before `main` | O(1), the result 32 bytes |
| `Http.get` | O(s + r + G) and at most 6 requests with its redirects (`spec/24 §2` rule 3), s the bytes it sends, r those of the responses it reads, which `spec/24 §4` rule 1 bounds, and G its grants (`spec/27 §9` rule 7) | O(s + r) |
| `Http.post` | O(s + r + G) and at most 6 requests with its redirects, as `Http.get` | O(s + r) |
| `Http.put` | O(s + r + G) and at most 6 requests with its redirects, as `Http.get` | O(s + r) |
| `Http.delete` | O(s + r + G) and at most 6 requests with its redirects, as `Http.get` | O(s + r) |
| `HttpServer.next` | expected O(1) to deliver a request the host has read; O(r) to read its r bytes (`spec/31 §6` rule 12) | O(r) |
| `HttpServer.reply` | O(r) to check and write a reply of r bytes; O(log c) for each connection closed for pressure over c with a reply pending (`spec/31 §6` rule 12) | O(r) |
| `HttpServer.close` | expected O(1) | O(1) |

The built-in methods (§2, `spec/18 §4` and `§5`, `spec/21 §2`, `spec/28`).

| Operation | Cost | Space |
| --- | --- | --- |
| `Text.len` | O(1) | O(1) |
| `List.len` | O(1) | O(1) |
| `Map.len` | O(1) | O(1) |
| `Set.len` | O(1) | O(1) |
| `HashMap.len` | O(1) | O(1) |
| `HashSet.len` | O(1) | O(1) |
| `BitSet.len` | O(1) | O(1) |
| `BitSet.size` | O(1) | O(1) |
| `Map.has` | O(log n) comparisons (ADR 0069) | O(1) |
| `Map.get` | O(log n) comparisons (ADR 0069) | O(1) |
| `Map.set` | O(log n) comparisons when `m` is held once (ADR 0069); O(n) otherwise | O(log n) when `m` is held once; O(n) otherwise |
| `Map.remove` | O(log n) comparisons when `m` is held once (ADR 0069); O(n) otherwise | O(log n) when `m` is held once; O(n) otherwise |
| `Map.with` | O(log n) comparisons when `m` is given up at the call; O(n) otherwise | O(log n) when `m` is given up at the call; O(n) otherwise |
| `Map.without` | O(log n) comparisons when `m` is given up at the call; O(n) otherwise | O(log n) when `m` is given up at the call; O(n) otherwise |
| `Map.update` | O(log n) comparisons and one call of `change` when `m` is held once; O(n) otherwise | O(log n) when `m` is held once; O(n) otherwise |
| `Map.keys` | O(n) | O(n) |
| `Map.values` | O(n) | O(n) |
| `Map.entries` | O(n) | O(n) |
| `Set.has` | O(log n) comparisons | O(1) |
| `Set.add` | O(log n) comparisons when `s` is held once; O(n) otherwise | O(log n) when `s` is held once; O(n) otherwise |
| `Set.remove` | O(log n) comparisons when `s` is held once; O(n) otherwise | O(log n) when `s` is held once; O(n) otherwise |
| `Set.with` | O(log n) comparisons when `s` is given up at the call; O(n) otherwise | O(log n) when `s` is given up at the call; O(n) otherwise |
| `Set.without` | O(log n) comparisons when `s` is given up at the call; O(n) otherwise | O(log n) when `s` is given up at the call; O(n) otherwise |
| `Set.first` | O(log n) | O(1) |
| `Set.last` | O(log n) | O(1) |
| `Set.between` | O(log n + l) comparisons, l the items listed | O(l), l the items listed |
| `Set.items` | O(n) | O(n) |
| `Set.union` | O(n + m) comparisons | O(n + m) |
| `Set.intersection` | O(n + m) comparisons | O(min(n, m)) |
| `Set.difference` | O(n + m) comparisons | O(n) |
| `Set.is_subset` | O(n + m) comparisons | O(1) |
| `HashMap.has` | expected O(\|k\|) | O(1) |
| `HashMap.get` | expected O(\|k\|) | O(1) |
| `HashMap.set` | expected amortized O(\|k\|) when `m` is held once; O(n) otherwise | amortized O(1) when `m` is held once; O(n) otherwise |
| `HashMap.remove` | expected amortized O(\|k\|) when `m` is held once; O(n) otherwise | amortized O(1) when `m` is held once; O(n) otherwise |
| `HashMap.with` | expected amortized O(\|k\|) when `m` is given up at the call; O(n) otherwise | amortized O(1) when `m` is given up at the call; O(n) otherwise |
| `HashMap.without` | expected amortized O(\|k\|) when `m` is given up at the call; O(n) otherwise | amortized O(1) when `m` is given up at the call; O(n) otherwise |
| `HashMap.update` | expected amortized O(\|k\|) and one call of `change` when `m` is held once; O(n) otherwise | amortized O(1) when `m` is held once; O(n) otherwise |
| `HashMap.keys` | O(n) | O(n) |
| `HashMap.values` | O(n) | O(n) |
| `HashMap.entries` | O(n) | O(n) |
| `HashMap.same_entries` | expected O(n · \|k\|) | O(1) |
| `HashSet.has` | expected O(\|k\|) | O(1) |
| `HashSet.add` | expected amortized O(\|k\|) when `s` is held once; O(n) otherwise | amortized O(1) when `s` is held once; O(n) otherwise |
| `HashSet.remove` | expected amortized O(\|k\|) when `s` is held once; O(n) otherwise | amortized O(1) when `s` is held once; O(n) otherwise |
| `HashSet.with` | expected amortized O(\|k\|) when `s` is given up at the call; O(n) otherwise | amortized O(1) when `s` is given up at the call; O(n) otherwise |
| `HashSet.without` | expected amortized O(\|k\|) when `s` is given up at the call; O(n) otherwise | amortized O(1) when `s` is given up at the call; O(n) otherwise |
| `HashSet.items` | O(n) | O(n) |
| `HashSet.union` | expected O(m · \|k\|) when `s` is given up at the call; expected O((n + m) · \|k\|) otherwise | O(n + m) |
| `HashSet.intersection` | expected O(min(n, m) · \|k\| + r log r), r the items of the result, or O(n · \|k\|) when that is smaller | O(r), r the items of the result |
| `HashSet.difference` | expected O(m · \|k\|) when `s` is given up at the call; expected O(n · \|k\|) otherwise | O(n) |
| `HashSet.is_subset` | expected O(n · \|k\|); O(1) when n > m | O(1) |
| `HashSet.same_items` | expected O(n · \|k\|) | O(1) |
| `Stack.push` | amortized O(1) when `s` is held once; O(n) otherwise | amortized O(1) when `s` is held once; O(n) otherwise |
| `Stack.pop` | amortized O(1) when `s` is held once; O(n) otherwise | amortized O(1) when `s` is held once; O(n) otherwise |
| `Stack.peek` | O(1) | O(1) |
| `Stack.items` | O(n) | O(n) |
| `Queue.push` | amortized O(1) when `q` is held once; O(n) otherwise | amortized O(1) when `q` is held once; O(n) otherwise |
| `Queue.pop` | amortized O(1) when `q` is held once; O(n) otherwise | amortized O(1) when `q` is held once; O(n) otherwise |
| `Queue.push_front` | amortized O(1) when `q` is held once; O(n) otherwise | amortized O(1) when `q` is held once; O(n) otherwise |
| `Queue.pop_back` | amortized O(1) when `q` is held once; O(n) otherwise | amortized O(1) when `q` is held once; O(n) otherwise |
| `Queue.peek` | O(1) | O(1) |
| `Queue.peek_back` | O(1) | O(1) |
| `Queue.items` | O(n) | O(n) |
| `PriorityQueue.push` | amortized O(log n) comparisons when `q` is held once; O(n) otherwise | amortized O(1) when `q` is held once; O(n) otherwise |
| `PriorityQueue.pop` | amortized O(log n) comparisons when `q` is held once; O(n) otherwise | amortized O(1) when `q` is held once; O(n) otherwise |
| `PriorityQueue.pop_ranked` | amortized O(log n) comparisons when `q` is held once; O(n) otherwise | amortized O(1) when `q` is held once; O(n) otherwise |
| `PriorityQueue.peek` | O(1) | O(1) |
| `PriorityQueue.peek_priority` | O(1) | O(1) |
| `PriorityQueue.items` | O(n log n) comparisons | O(n) |
| `BitSet.has` | O(1) | O(1) |
| `BitSet.add` | O(1) when `b` is held once; O(n / 64) otherwise | O(1) when `b` is held once; O(n / 64) otherwise |
| `BitSet.remove` | O(1) when `b` is held once; O(n / 64) otherwise | O(1) when `b` is held once; O(n / 64) otherwise |
| `BitSet.with` | O(1) when `b` is given up at the call; O(n / 64) otherwise | O(1) when `b` is given up at the call; O(n / 64) otherwise |
| `BitSet.without` | O(1) when `b` is given up at the call; O(n / 64) otherwise | O(1) when `b` is given up at the call; O(n / 64) otherwise |
| `BitSet.union` | O(n / 64) | O(n / 64) |
| `BitSet.intersection` | O(n / 64) | O(n / 64) |
| `BitSet.difference` | O(n / 64) | O(n / 64) |
| `BitSet.is_subset` | O(n / 64) | O(1) |
| `BitSet.first` | O(n / 64) | O(1) |
| `BitSet.last` | O(n / 64) | O(1) |
| `BitSet.items` | O(n / 64 + l), l the members | O(l), l the members |
| `Int.to_i8` | O(1), the `overflow` obligation bounding `x` to 64 bits | O(1) |
| `Int.to_i16` | O(1), the `overflow` obligation bounding `x` to 64 bits | O(1) |
| `Int.to_i32` | O(1), the `overflow` obligation bounding `x` to 64 bits | O(1) |
| `Int.to_i64` | O(1), the `overflow` obligation bounding `x` to 64 bits | O(1) |
| `Int.to_u8` | O(1), the `overflow` obligation bounding `x` to 64 bits | O(1) |
| `Int.to_u16` | O(1), the `overflow` obligation bounding `x` to 64 bits | O(1) |
| `Int.to_u32` | O(1), the `overflow` obligation bounding `x` to 64 bits | O(1) |
| `Int.to_u64` | O(1), the `overflow` obligation bounding `x` to 64 bits | O(1) |
| `Int.to_int` | O(d) | O(d) |
| `F.to_i8` | O(1) | O(1) |
| `F.to_i16` | O(1) | O(1) |
| `F.to_i32` | O(1) | O(1) |
| `F.to_i64` | O(1) | O(1) |
| `F.to_u8` | O(1) | O(1) |
| `F.to_u16` | O(1) | O(1) |
| `F.to_u32` | O(1) | O(1) |
| `F.to_u64` | O(1) | O(1) |
| `F.to_int` | O(1) | O(1) |
| `F.wrapping_add` | O(1) | O(1) |
| `F.wrapping_sub` | O(1) | O(1) |
| `F.wrapping_mul` | O(1) | O(1) |
| `F.saturating_add` | O(1) | O(1) |
| `F.saturating_sub` | O(1) | O(1) |
| `F.saturating_mul` | O(1) | O(1) |
| `F.bit_and` | O(1) | O(1) |
| `F.bit_or` | O(1) | O(1) |
| `F.bit_xor` | O(1) | O(1) |
| `F.bit_not` | O(1) | O(1) |
| `F.shift_right` | O(1) | O(1) |
| `F.wrapping_shift_left` | O(1) | O(1) |

The standard modules `std.limit` and `std.collections` (`spec/27 §10`, `spec/28`), with n the length of the list a conversion takes. `std.time` and `std.drive` declare measures, kinds and constants only, which are values.

| Operation | Cost | Space |
| --- | --- | --- |
| `Limit.acquire` | O(1) under the bucket's lock when a token is left and no call waits; amortized O(1) to join and leave the bucket's queue when the call waits | O(1), one queue entry for a call that waits |
| `std.limit.limiter` | O(1) to install, one bucket of `at_most` tokens | O(1) |
| `std.collections.empty_stack` | O(1) | O(1) |
| `std.collections.empty_queue` | O(1) | O(1) |
| `std.collections.empty_set` | O(1) | O(1) |
| `std.collections.empty_hash_map` | O(1) | O(1) |
| `std.collections.empty_hash_set` | O(1) | O(1) |
| `std.collections.lowest_first` | O(1) | O(1) |
| `std.collections.highest_first` | O(1) | O(1) |
| `std.collections.empty_bit_set` | O(n / 64), n the `size` | O(n / 64) |
| `std.collections.to_stack` | O(n) | O(n) |
| `std.collections.to_queue` | O(n) | O(n) |
| `std.collections.to_set` | O(n log n) comparisons; O(n) comparisons when `xs` is sorted | O(n) |
| `std.collections.to_hash_set` | expected O(n · \|k\|) | O(n) |
| `std.collections.to_hash_map` | expected O(n · \|k\|) | O(n) |

The methods of `F64` and `F32` and the conversions into the float types (`spec/29 §14`, `§18`), `F` being every fixed-width integer type.

| Operation | Cost | Space |
| --- | --- | --- |
| `F64.abs` | O(1) | O(1) |
| `F64.sqrt` | O(1) | O(1) |
| `F64.fma` | O(1) | O(1) |
| `F64.rem` | O(1) | O(1) |
| `F64.floor` | O(1) | O(1) |
| `F64.ceil` | O(1) | O(1) |
| `F64.trunc` | O(1) | O(1) |
| `F64.round_half_even` | O(1) | O(1) |
| `F64.round_half_away` | O(1) | O(1) |
| `F64.copy_sign` | O(1) | O(1) |
| `F64.ieee_min` | O(1) | O(1) |
| `F64.ieee_max` | O(1) | O(1) |
| `F64.clamp` | O(1) | O(1) |
| `F64.ieee_eq` | O(1) | O(1) |
| `F64.ieee_ne` | O(1) | O(1) |
| `F64.ieee_lt` | O(1) | O(1) |
| `F64.ieee_le` | O(1) | O(1) |
| `F64.ieee_gt` | O(1) | O(1) |
| `F64.ieee_ge` | O(1) | O(1) |
| `F64.is_nan` | O(1) | O(1) |
| `F64.is_finite` | O(1) | O(1) |
| `F64.is_infinite` | O(1) | O(1) |
| `F64.is_sign_negative` | O(1) | O(1) |
| `F64.is_zero` | O(1) | O(1) |
| `F64.is_positive_zero` | O(1) | O(1) |
| `F64.is_negative_zero` | O(1) | O(1) |
| `F64.to_bits` | O(1) | O(1) |
| `F64.to_int_exact` | O(1) | O(1), an `Int` of at most 1024 bits |
| `F32.abs` | O(1) | O(1) |
| `F32.sqrt` | O(1) | O(1) |
| `F32.fma` | O(1) | O(1) |
| `F32.rem` | O(1) | O(1) |
| `F32.floor` | O(1) | O(1) |
| `F32.ceil` | O(1) | O(1) |
| `F32.trunc` | O(1) | O(1) |
| `F32.round_half_even` | O(1) | O(1) |
| `F32.round_half_away` | O(1) | O(1) |
| `F32.copy_sign` | O(1) | O(1) |
| `F32.ieee_min` | O(1) | O(1) |
| `F32.ieee_max` | O(1) | O(1) |
| `F32.clamp` | O(1) | O(1) |
| `F32.ieee_eq` | O(1) | O(1) |
| `F32.ieee_ne` | O(1) | O(1) |
| `F32.ieee_lt` | O(1) | O(1) |
| `F32.ieee_le` | O(1) | O(1) |
| `F32.ieee_gt` | O(1) | O(1) |
| `F32.ieee_ge` | O(1) | O(1) |
| `F32.is_nan` | O(1) | O(1) |
| `F32.is_finite` | O(1) | O(1) |
| `F32.is_infinite` | O(1) | O(1) |
| `F32.is_sign_negative` | O(1) | O(1) |
| `F32.is_zero` | O(1) | O(1) |
| `F32.is_positive_zero` | O(1) | O(1) |
| `F32.is_negative_zero` | O(1) | O(1) |
| `F32.to_bits` | O(1) | O(1) |
| `F32.to_int_exact` | O(1) | O(1), an `Int` of at most 128 bits |
| `Int.to_f64` | O(d) | O(1) |
| `F.to_f64` | O(1) | O(1) |
| `Int.to_f32` | O(d) | O(1) |
| `F.to_f32` | O(1) | O(1) |
| `F64.to_f32` | O(1) | O(1) |
| `F32.to_f64` | O(1) | O(1) |

The methods of `Decimal` and the conversions into it (`spec/29 §16`), with d the limbs of the receiver's coefficient, or of the integer converted, and the methods of `Complex` (`spec/29 §19`).

| Operation | Cost | Space |
| --- | --- | --- |
| `Decimal.widen` | O(d), a multiplication by a constant power of ten | O(d) |
| `Decimal.rescale_exact` | O(d²), one division | O(d) |
| `Decimal.rescale` | O(d²), one division | O(d) |
| `Decimal.divide` | O(d²), one division, d the limbs of the larger coefficient | O(d) |
| `Decimal.remainder` | O(d²), one division, d the limbs of the larger coefficient | O(d) |
| `Decimal.to_int` | O(d²), one division | O(d) |
| `Decimal.to_f64` | O(1) when \|c\| < 2^53 and s ≤ 22, c the coefficient and s the scale; O(d²) otherwise | O(1) |
| `Decimal.to_f32` | O(1) when \|c\| < 2^53 and s ≤ 22, c the coefficient and s the scale; O(d²) otherwise | O(1) |
| `Decimal.abs` | O(d) | O(d) |
| `Decimal.coefficient` | O(d) | O(d) |
| `Int.to_decimal` | O(d) | O(d) |
| `F.to_decimal` | O(1) | O(1) |
| `F64.to_decimal` | O(1), the coefficient at a scale of at most 38 having at most 347 digits | O(1) |
| `F32.to_decimal` | O(1), the coefficient at a scale of at most 38 having at most 77 digits | O(1) |
| `Complex.conj` | O(1) | O(1) |
| `Complex.scale` | O(1) | O(1) |
| `Complex.norm_sqr` | O(1) | O(1) |

The methods and shape fields of the dense values (`spec/29 §17`), with n the elements of the receiver. Every kernel runs in O(1) space beyond its result, or beyond the matrix it factors or the right-hand side it solves, except that an operand that is a view of another layout than row-major is first copied, within the memory budget.

| Operation | Cost | Space |
| --- | --- | --- |
| `Array.len` | O(1) | O(1) |
| `Array.get` | O(1) | O(1) |
| `Array.set` | O(1) when `a` and its storage are held once; O(n) otherwise | O(1) when `a` and its storage are held once; O(n) otherwise |
| `Array.at` | O(1) | O(1) |
| `Array.slice` | O(1), a view | O(1) |
| `Array.compact` | O(n) | O(n) |
| `Array.map` | O(n) and n calls of `each` | O(n) |
| `Array.zip_map` | O(n) and n calls of `each` | O(n) |
| `Array.update` | O(n) and n calls of `each` | O(1) when `a` and its storage are held once; O(n) otherwise |
| `Array.fold` | O(n) and n calls of `step` | O(1) beyond the accumulator |
| `Array.multiply_elements` | O(n) | O(n) |
| `Array.divide_elements` | O(n) | O(n) |
| `Array.to_list` | O(n) | O(n) |
| `Array.to_tensor` | O(1), a view | O(1) |
| `Array.sum` | O(n) | O(1); O(n) when an operand is a view of another layout than row-major |
| `Array.dot` | O(n) | O(1); O(n) when an operand is a view of another layout than row-major |
| `Array.norm2` | O(n) | O(1); O(n) when an operand is a view of another layout than row-major |
| `Array.all_finite` | O(n) | O(1) |
| `Array.to_finite` | O(n) | O(1) |
| `Array.add_scaled` | O(n) | O(1) when `y` and its storage are held once; O(n) otherwise |
| `Array.scale` | O(n) | O(1) when `x` and its storage are held once; O(n) otherwise |
| `Array.sum_exact` | O(n) | O(1) |
| `Array.dot_exact` | O(n) | O(1) |
| `Matrix.rows` | O(1) | O(1) |
| `Matrix.columns` | O(1) | O(1) |
| `Matrix.get` | O(1) | O(1) |
| `Matrix.set` | O(1) when `m` and its storage are held once; O(n) otherwise | O(1) when `m` and its storage are held once; O(n) otherwise |
| `Matrix.at` | O(1) | O(1) |
| `Matrix.row` | O(1), a view | O(1) |
| `Matrix.column` | O(1), a view | O(1) |
| `Matrix.block` | O(1), a view | O(1) |
| `Matrix.transpose` | O(1), a view | O(1) |
| `Matrix.compact` | O(n) | O(n) |
| `Matrix.map` | O(n) and n calls of `each` | O(n) |
| `Matrix.zip_map` | O(n) and n calls of `each` | O(n) |
| `Matrix.update` | O(n) and n calls of `each` | O(1) when `m` and its storage are held once; O(n) otherwise |
| `Matrix.fold` | O(n) and n calls of `step` | O(1) beyond the accumulator |
| `Matrix.multiply_elements` | O(n) | O(n) |
| `Matrix.divide_elements` | O(n) | O(n) |
| `Matrix.to_tensor` | O(1), a view | O(1) |
| `Matrix.sum` | O(n) | O(1); O(n) when an operand is a view of another layout than row-major |
| `Matrix.row_sums` | O(n) | O(r), r the rows; O(n) when the receiver is a view of another layout than row-major |
| `Matrix.column_sums` | O(n) | O(c), c the columns; O(n) when the receiver is a view of another layout than row-major |
| `Matrix.all_finite` | O(n) | O(1) |
| `Matrix.to_finite` | O(n) | O(1) |
| `Matrix.multiply` | O(r · c · q), r and c the rows and columns of the receiver and q the columns of `by` | O(r · q); O(n) more when an operand is a view of another layout than row-major |
| `Matrix.multiply_array` | O(r · c), r and c the rows and columns of the receiver | O(r); O(n) more when the receiver is a view of another layout than row-major |
| `Matrix.add_product` | O(r · k · q), r and q the rows and columns of the receiver and k the columns of `of` | O(1) when the receiver and its storage are held once; O(r · q) otherwise; O(r · k + k · q) more when an operand is a view of another layout than row-major |
| `Matrix.scale` | O(n) | O(1) when `x` and its storage are held once; O(n) otherwise |
| `Matrix.sum_exact` | O(n) | O(1) |
| `Matrix.lu` | O(r³), r the rows, also when it finds no factorization | O(r²) |
| `Matrix.cholesky` | O(r³), r the rows, also when it finds no factorization | O(r²) |
| `Matrix.solve` | O(r³ + r² · q), r the rows and q the columns of `rhs` | O(r² + r · q) |
| `Matrix.solve_array` | O(r³), r the rows | O(r²) |
| `Matrix.solve_lower` | O(r² · q), r the rows and q the columns of `rhs` | O(r · q) |
| `Matrix.solve_upper` | O(r² · q), r the rows and q the columns of `rhs` | O(r · q) |
| `Tensor.rank` | O(1) | O(1) |
| `Tensor.dim` | O(1) | O(1) |
| `Tensor.get` | O(1) | O(1) |
| `Tensor.set` | O(1) when `t` and its storage are held once; O(n) otherwise | O(1) when `t` and its storage are held once; O(n) otherwise |
| `Tensor.at` | O(1) | O(1) |
| `Tensor.permute` | O(rank), a view | O(rank) |
| `Tensor.reshape` | O(rank) for a contiguous tensor, a view; O(n) otherwise, a compacting copy | O(rank) for a contiguous tensor; O(n) otherwise |
| `Tensor.to_array` | O(1), a view | O(1) |
| `Tensor.to_matrix` | O(1), a view | O(1) |
| `Tensor.compact` | O(n) | O(n) |
| `Tensor.map` | O(n) and n calls of `each` | O(n) |
| `Tensor.zip_map` | O(n) and n calls of `each` | O(n) |
| `Tensor.update` | O(n) and n calls of `each` | O(1) when `t` and its storage are held once; O(n) otherwise |
| `Tensor.fold` | O(n) and n calls of `step` | O(1) beyond the accumulator |
| `Tensor.multiply_elements` | O(n) | O(n) |
| `Tensor.divide_elements` | O(n) | O(n) |
| `Tensor.sum` | O(n) | O(1) for `t.sum()`; O(n / l) for `t.sum(axis: k)`, l the length along `k`; O(n) more when the receiver is a view of another layout than row-major |
| `Tensor.all_finite` | O(n) | O(1) |
| `Tensor.to_finite` | O(n) | O(1) |
| `Tensor.sum_exact` | O(n) | O(1) |
| `Tensor.contract` | O(p · l · q), l the length of the contracted axis, p the elements of the receiver over l, and q those of `with` over l | O(p · q); O(n) more when an operand is a view of another layout than row-major |
| `Lu.size` | O(1) | O(1) |
| `Lu.solve` | O(s² · q), s the `size` and q the columns of `rhs` | O(s · q) |
| `Lu.factors` | O(1), a view | O(1) |
| `Lu.pivots` | O(s), s the `size` | O(s) |

The tables of `spec/21 §2`, `spec/22 §2` and `spec/28`, and the cost rules of `spec/23 §6`, `spec/27 §10` and `spec/29`, state the same bounds in their chapters' words. The operators of the numeric types are not operations of these tables: a first cell names a function, a capability's operation or a method, and an operator has no such name. Each costs what its chapter states: every operator of `F64`, `F32` and `Complex` is O(1) (`spec/29 §14`, `§18`, `§19`), those of `Decimal` are as `spec/29 §16` rule 13 says, and the element-wise operators of a dense value are O(n) (`spec/29 §17`).
