# 0107. Data layout

- Status: Accepted
- Date: 2026-10-15
- Deciders: Una project (accepted on 2026-10-15)
- Resolves: issue #736
- Target: the native backend (`spec/16`), both its debug backend (Cranelift) and its optimized backend (ADR 0106, #522). No edition changes: the representation is not observable (`spec/16 §4`), and no program, output, failure, abort or trace changes.
- Amends: `spec/16 §4` rules 1 and 2, `spec/18 §7`; a dated note on ADR 0055 and ADR 0066.

## Context

Today the native backend holds every value in one 64-bit word (ADR 0055, `spec/16 §4`):

- An `Int`, a `Bool`, a fixed-width value and a variant without payload are immediates: odd words, or 0.
- Every other value is a handle, `(index + 1) << 1`, into a thread-local slot table (`crates/una-rt/src/values.rs`). A slot holds a reference count and an `Object`. A record, a variant with a payload and a tuple are `Object::Data { tag, fields: Vec<i64> }`.
- Generated code reaches nothing directly. It constructs a record by `una_rt_data` and one `una_rt_push` per field, reads a field by a runtime call, and releases by `una_rt_release`. Each call borrows the heap's `RefCell`, checks the handle, and indexes a `Vec`.
- A fixed-width value is a tagged word (`spec/18 §7`). Its arithmetic among values whose range fits a tagged word is a machine instruction, but its methods (`wrapping_add`, `bit_xor`, `to_u64` and the others of `spec/18 §5`) are runtime calls through `una_rt_fixed`, which go through an arbitrary-precision integer.
- A `List[U8]` holds one 8-byte word per byte.
- The state of a `for` loop, the results of an `edit` call, and the result of `set_owned` cross block and call boundaries as a heap tuple: one `una_rt_data`, one push per item, and a release, per iteration or call.
- Generic code is compiled once (ADR 0062 rule 11, ADR 0066), and assumes that every value is one word that the runtime can retain, release, compare and render without knowing its type.

This keeps the runtime simple and safe:

- Memory safety needs no `unsafe` code outside `ffi.rs` (ADR 0058).
- A use of a freed object is a counted fault (`faults()`), never a read of freed memory. A debug build keeps freed slots in quarantine (#201).
- The debug counters (`faults`, `live`, `copies`, `fallbacks`) see every object, and scaling tests rely on them.
- The memory budget (ADR 0061) counts every byte through the `cap` allocator.

But every access to a record is a call, every record is two allocations (a slot's object and its `Vec`, grown by pushes), and fixed-width code pays a call and a conversion per method. These are the costs that #736 names, and they dominate small kernels (Evidence).

ADR 0106 (#522, Proposed in parallel) adds an optimized backend that emits C, compiled with `-fwrapv -fno-strict-aliasing` and no undefined behavior (its RB-2). It needs one layout that both backends implement, defined at the boundary between Core IR and a backend, with record passing fixed explicitly, since that fixes the C signatures. ADR 0106 keeps `Int` as a tagged 63-bit word that promotes, keeps reference counting, and returns failures as a tag and a payload. This ADR is that layout.

The constraints:

- **Native equals the interpreter.** The equivalence suite (`spec/16 §5`) stays the authority, and every rule below is a change of representation only.
- **Every safety property is kept**, with no exception for the optimized backend: memory safety under any handle the generated code holds (stale or corrupt included), reference counting with in-place updates (`spec/16 §4` rule 7), bounds checks, the memory budget, the debug counters, and the confinement of `unsafe` Rust to `ffi.rs`. When a choice trades safety for speed, this ADR picks safety.
- **Best average-case complexity** (CLAUDE.md): no operation becomes slower in its order, and each choice states its cost.

## Decision

### 1. Representations

A Core IR type has one of these representations at the boundary to a backend. The lowering decides it from the type alone, so the Cranelift backend and the C backend derive the same one.

| Type | Representation | Width |
|---|---|---|
| `Int`, refined or not | tagged word (unchanged): odd for a 63-bit value, a handle for a promoted one | 64 bits |
| `I8`, `I16`, `I32`, `I64` | raw two's complement integer, no tag | its own width in registers; a 64-bit cell in a record (rule 3) |
| `U8`, `U16`, `U32`, `U64` | raw unsigned integer, no tag | as above |
| `Bool` | raw 0 or 1 | as above |
| a measured type (ADR 0104) | its magnitude's representation | |
| `Unit` and a variant without payload | immediate word (unchanged) | 64 bits |
| `Text`, `List`, `Map`, closure, record, variant with a payload, tuple | handle (rule 2) | 64 bits |
| a type parameter | uniform word (rule 4) | 64 bits |

A raw value carries no tag, so it is never retained, released or followed. Its arithmetic is the checked arithmetic of `spec/18 §3` on the machine type: an overflow check where the obligations do not prove the range, and the wrapping and bit methods of `spec/18 §5` as one or two instructions, with no runtime call and no arbitrary-precision integer. In the C backend these are the checked builtins and unsigned arithmetic that RB-2 of ADR 0106 already requires.

### 2. Handles stay checked indices

A heap value is still a handle into the thread's slot table, an even nonzero word. It does **not** become a pointer. It now carries a generation: `(generation << 33) | ((index + 1) << 1)`, with an index below 2^32 - 1 and a generation of 30 bits, so bit 63 is 0. Decoding first checks bit 0 is 0, which rejects every odd word, every tagged `Int` included. It then masks bits 1 to 32 for `index + 1` and takes bits 33 to 62 for the generation. The index is that field minus 1, compared with the table's length as an **unsigned** integer, so a word of 0 decodes to an index that the compare rejects. Generations start at 1, so generation 0 never matches a live slot, and every even word with zero high bits fails too. Any other raw value misread as a handle either fails a check or reads a live object of the expected layout: memory safe, and possible only through a compiler bug.

- A slot holds the reference count, the object's **layout id** (rule 3), its **generation**, and the address of the object's storage. A free slot has layout id 0, which no layout uses.
- **Generations.** A new slot starts at generation 1. Freeing a slot increments its generation, and a new object in that slot gets a handle with the new generation. So a stale handle never matches the slot's current object, even one of the same layout: without the generation it would read another value's fields, memory safe but a silent read that could cross labels (`spec/07`). A slot whose generation reaches 2^30 - 1 is retired, never reused, so a generation never wraps; the cost is one slot of 32 bytes per 2^30 reuses. A debug build keeps the quarantine of #201 as well.
- **The table never moves.** It is segmented: segment k holds 2^(k+4) slots, and a fixed directory of segment addresses, allocated with the table and never resized, finds a slot from its index's leading bit (one `clz`, one load). A segment, once allocated, keeps its address until the thread's heap is dropped. So no slot address, and no directory address, can dangle while the heap lives. The table grows in O(1) amortized per new slot, with no copy.
- **One table per heap, never shared.** Each task has its own heap and table (`spec/16 §4` rule 6), and a handle never crosses threads: values are copied at the fork and the join, as today. The directory is reached through the thread's `Hot` record (ADR 0102), which `install` sets with the rest of `Hot`.
- **An object's storage does not move while its slot is live**, except inside a runtime call that grows it (a packed list's `append`, rule 5).
- **Addresses are recomputed after every runtime call.** This is a rule of the lowering in both backends: the code they emit never uses an object's or a slot's address computed before a runtime call after that call. It recomputes the address from the handle, with the checks below. A backend's own optimizer may then reuse a value only where the language it compiles to allows it (Cranelift's IR, or C without undefined behavior), whatever it inlines, so the rule holds with or without link-time optimization across `una-rt`. It does not rest on the call being opaque. The lowering never marks a load of the directory, a slot or an object's storage as invariant: in Cranelift, these loads carry no `readonly` or `can_move` flag, so the e-graph cannot reuse or hoist them across a call. Release builds do not link `una-rt` with cross-language link-time optimization, and the rule above would hold if they did.
- Generated code reads a record's field inline, with no runtime call:
  1. check that bit 0 of the handle is 0, then `index < length`, unsigned, the length read from the table header;
  2. find the slot through the directory, and check `slot.layout == expected` and `slot.generation == handle's generation`;
  3. load the field at its constant offset from `slot.address`.
  A bit test, three compares and three or four loads. Two reads of the same handle with no runtime call between them share one check and one address.
- When a check fails, the code calls today's runtime path for that operation, which counts the fault and answers as today (`values::faults`). The fast path never decides anything the slow path would not.
- **One declared layout for the slot and the table header.** They are `#[repr(C)]` structs in `una-rt`, and the C backend reads them through struct types from one generated header, never through computed byte offsets. Both sides carry static assertions of their size and of each field's offset (`const` assertions in Rust, `_Static_assert` in the header), so the two cannot drift. Cranelift lowering takes the same offsets from the same Rust constants. This is the only access to runtime memory that generated code makes, and ADR 0106's RB-2 names it as its single allowed form of indexing.

So a stale handle, a handle whose slot was reused (by any layout), and a word that the generated code wrongly takes for a handle (a compiler bug, or a raw cell read as a word) read either the object the handle was made for or nothing: never freed memory, never past the end of an object, and never a raw cell as a handle without the same check. This keeps the property that today's `RefCell` lookup gives, in both backends, and makes the C backend memory safe even if its compiler output is wrong. A pointer would save the directory lookup, the bit test and the three compares per access (Evidence measures it), and would lose that property.

The directory and an object's storage are reached by generated code through addresses that the runtime publishes in `ffi.rs`, where the `// SAFETY:` comments state the invariants above: segments never move, storage moves only inside runtime calls, no Rust borrow of the heap is held while compiled code runs (ADR 0102 rule 2 already guarantees it), and a table belongs to one thread. Nothing else in `una-rt` becomes `unsafe`.

### 3. Records, variants and tuples are one object with inline fields

A record kind, a variant with a payload, and a tuple type have a **layout**: a fixed sequence of 64-bit cells, one per field, in declaration order, each marked word or raw.

- A field whose type has a raw representation (rule 1) is a raw cell. Every other field is a word cell.
- The compiler emits one static descriptor per layout: its id, its cell count, and the cells' marks. Ids are assigned per program, deterministically, from the kind's module path, name and variant, so a build is reproducible. Ids never leave the program that assigned them: a task's fork and join copy values within one executable, and JSON and rendering write values, never ids. So ids need not be stable between builds.
- The object's storage is the cells, allocated once with their exact size through the runtime's allocator, so the memory budget counts it as it counts every object (ADR 0061). The slot's tag of today becomes the layout id.
- Construction is one allocation, then inline stores. A field edit and `reuse` (#30, ADR 0069) keep their rule: in place when the count is 1 at the last use, otherwise a copy of the cells, with a retain of each word cell, and the copy counted as today's `fallbacks` or `copies`.
- Release, equality, ordering, map keys (`spec/21`), rendering, JSON (`spec/23`) and the copy at a task's fork and join (`spec/16 §4` rule 6) read the layout's marks: they retain, release and follow word cells only, and compare raw cells as integers of the field's type, which the descriptor also records. A raw cell is never interpreted as a handle.
- Cells are 64 bits even for `U8` or `Bool`. Packing would save bytes on records with several narrow fields, at the cost of per-field widths in every runtime walk; it is left to a later decision, with this one's ids and descriptors as its base.

A generic kind (for example `Option[T]`, `Result[T, E]`) has one layout for all its instantiations, with a word cell for each field whose type mentions a parameter. Its code stays compiled once.

### 4. The uniform word at generic and closure boundaries

Generic functions, generic kinds' parameter fields, closures and the runtime's generic operations (`map`, `fold`, `sort`, a map's keys and values, `{x}` rendering) keep the uniform word of today: ADR 0062 rule 11 and ADR 0066's single compiled copy do not change.

- Where a raw value meets a uniform position, the lowering inserts a conversion: **box** a raw value to a word, which is the tagged word when the value fits 63 bits and a promoted integer otherwise (only `I64` and `U64` values outside the tagged range allocate); and **unbox** a word to a raw value, which is an untag, or a read of a promoted integer, whose range the type already guarantees.
- **Boxing is canonical.** A value that fits 63 bits is always the tagged word, never a promoted integer, as an `Int` is today. So a boxed raw value and the same value computed as an `Int` are the same word, and equality, ordering and map keys agree between them. Tests check values at -2^62 - 1, -2^62, 2^62 - 1, 2^62 and the type's bounds.
- **Unboxing never truncates.** A word that is not an integer in the type's range, which the type system rules out, fails closed: the runtime aborts the run as for an internal fault, never truncates. This covers `Bool` (0 or 1 only) and every value that reaches generated code from the runtime, the host or JSON decoding, which `una-rt` builds as typed values.
- A function with a raw parameter or result that is used as a value (`spec/16 §4` rule 7) is reached through an adapter: a small generated function with the uniform signature that unboxes, calls, and boxes. A direct call uses the raw signature.
- ADR 0066's descriptor for a constrained parameter keeps describing words. Its comparison and `to_int` read a fixed-width word as today.

The cost is one or two instructions per crossing, and an allocation only for a 64-bit value beyond 63 bits that crosses into generic code. Code without generics pays nothing.

**Only two kinds of heap object hold raw values:** the objects of rule 3, through their layout's marks, and the packed lists of rule 5, through their layout id. Every other heap object holds words only, and a raw value is boxed by this rule when it enters one: a closure's captured environment, a handler instance's cells, a map's keys and values, a list of words, and the values a task copies at its fork and join. So no runtime walk over those objects can meet a raw value.

### 5. Packed lists of raw elements

A `List[T]` whose element type has a raw representation is a packed list: its elements are stored at the type's own width (1, 2, 4 or 8 bytes; `Bool` as 1 byte).

- **Layout ids per element type.** A packed list's slot carries a layout id that names its element type: one id each for `I8`, `U8`, `I16`, `U16`, `I32`, `U32`, `I64`, `U64` and `Bool`, and one for a list of words. So a `List[U8]` taken for a `List[U64]` fails the layout check instead of reading eight times past its elements.
- **Storage.** The list's storage is a header, its length and its capacity, followed by the elements. Every list has its storage, the empty list included, so the checked sequence never meets a null address; an empty list costs the 16-byte header.
- **Checked access.** An inline index or `set` runs rule 2's sequence with the list's layout id: unsigned `index < table length`, then `slot.layout == expected` and the generation; then it loads the length from the storage header and checks `i < length`, unsigned. An index that is a tagged `Int` is untagged first, so a negative index fails the unsigned compare; an index that is not tagged (a promoted `Int`, beyond 63 bits) goes to today's runtime path and is never truncated, since 2^64 + 1 would truncate to 1; then it loads or stores the element at `header + i × width`. A failed check goes to today's runtime path, which reports the failure or fault exactly as today.
- **Reload.** `append`, and any `set` that copies a shared list, is a runtime call, and it may move the storage. The rule of rule 2 applies: after it, the address and the length are recomputed from the handle.

- Index, `set`, `append` and iteration read and write the element directly, with today's bounds checks and today's complexities: O(1) index and `set`, amortized O(1) `append`, O(n) copy when the list is shared (#30).
- A packed list that meets a generic operation is read through the boxing of rule 4, element by element, as it is visited; the list is never converted as a whole.
- Equality, ordering, rendering and JSON of a packed list go through the same element type, so their output is unchanged.

A `List[U8]` of n bytes takes n bytes of elements instead of 8n.

### 6. Loop state and multiple results in registers

The state of a `for` loop, the results of a call with `edit` arguments, and the result of `set_owned` (`spec/17 §4`) are a Core IR tuple that today's lowering allocates. They become multiple values instead:

- A loop's state is carried in block parameters (Cranelift) or local variables (C), one per item, in its representation of rule 1.
- A function that returns several values returns them as multiple results (Cranelift) or as a returned struct by value (C), together with the failure tag and payload of `spec/16 §4` rule 3.
- A tuple that the program builds as a value (`let t = (a, b)`, a tuple in a list) stays an object of rule 3.

Reference counts do not change: an item that is a handle is moved or retained exactly as today's tuple field was.

**On a failure.** When the returned tag is a failure, the result slots of the struct are not owned and hold no defined value: the caller never reads, retains or releases them, and reads only the payload. Before it returns a failure, the callee releases everything it owns, including an owned `edit` argument it took over, as today's lowering releases its owned values on a failure path. The caller's `edit` binding keeps its value before the call (`spec/17 §5`), which the caller still holds, since an argument moves only when the caller never reads it again, including on its failure path (`spec/16 §4` rule 7). When a failure leaves a loop, the loop's state items are released one by one, word items only, by their representation; raw items need nothing.

### 7. Passing conventions at the backend boundary

ADR 0106 needs these fixed, because they are the C signatures:

1. A raw value is passed and returned by value, in its machine type (`int8_t` … `uint64_t`, `bool` as `uint8_t`).
2. A word (tagged `Int`, immediate, handle, type parameter) is passed and returned as `int64_t` by value.
3. A record, variant or tuple object is **passed by handle**, by value: the callee receives the word, and borrows or owns it under today's borrow inference (`spec/16 §4` rule 7). Objects are never passed by value as a C struct, so a caller's copy never diverges from the heap's.
4. Multiple results (rule 6) and a failure are returned as one struct by value: the failure tag, then the results in order, then the payload.
5. Capabilities and constraint descriptors are passed as today (`spec/16 §4` rule 4).

### 8. Regions are deferred

#736 lists a region layout, and the roadmap lists implicit per-request regions for v0.2, as a backend allocation strategy with no syntax (`docs/plan/backlog.md`). This ADR does not adopt them yet, so that roadmap item stays open:

- A region (an arena freed at once at the end of a scope) needs to know that nothing allocated in it escapes the scope. Una has no mutable aliasing, but values escape through results, `edit` arguments, loop state and captured closures. An escape analysis sound for all of them is a design of its own, with its own proof obligations.
- In-place updates rely on exact reference counts (`spec/16 §4` rule 7). An object in a region with a count that a region free ignores would need a second ownership regime in every runtime operation.
- The memory budget counts bytes as they are allocated and freed. A region frees late, so a program could exceed the budget under regions where today it does not, which is an observable change (U6003).
- Rules 2 and 3 already remove most of the per-object cost that regions target: one allocation per record, no `Vec` growth. The Evidence measures what remains.

A later ADR (#750) can add regions or escape analysis for values a sound analysis proves local, with these rules as its base.

### 9. Debug builds and the counters

- `faults`, `live`, `copies` and `fallbacks` count what they count today: `live` is the number of occupied slots, which rule 2 keeps; a fault is any failed check of rule 2 or of a runtime operation; `copies` and `fallbacks` are counted where rules 3 and 5 copy.
- A debug build keeps the quarantine of freed slots (#201), so a stale handle in a test is a fault and never reads a reused slot.
- A debug build also checks, on every boxing of rule 4, that the value is in its type's range, and on every unboxing that the word is an integer of that range, as a debug assertion in the generated code: a lowering bug fails a test instead of computing silently.

### 10. Cost model

Per operation, in calls into `una-rt` and memory accesses, today against this design (n is a list's length, f a record's field count):

| Operation | Today | Proposed |
|---|---|---|
| construct a record | 1 + f calls, 2 allocations, `Vec` growth | 1 call, 1 allocation of exact size, f stores |
| read a field | 1 call (heap borrow, handle check, `Vec` index) | inline: 1 `clz`, 3 to 4 loads, a bit test and 3 compares; shared by later reads of the same handle before a call |
| release a record (last reference) | 1 call, f releases inside | 1 call, releases of word cells only |
| fixed-width method (`wrapping_add`, `bit_xor`, …) | 1 call, big-integer conversion | 1 to 2 instructions |
| fixed-width arithmetic with an overflow check | tag, check, untag | 1 instruction and a flag test |
| loop iteration with k state items | 1 allocation, k pushes, 1 release | none |
| `List[U8]` element read in a loop | 1 call, 8 bytes per element | inline load, 1 byte per element |
| raw value into generic code | none | 1 to 2 instructions; 1 allocation for a 64-bit value outside 63 bits |

**Complexity.** Every operation keeps its order: O(1) field access, construction in O(f), O(1) list index and amortized O(1) append, O(n) copy on write. Space falls: a record goes from a slot plus a `Vec` with capacity rounded up to a power of two, to a slot plus 8f bytes; a packed list of a type of w bytes from 8n to wn. Boxing at a generic boundary is O(1) per crossing, and a packed list visited by a generic operation is boxed element by element, O(n) for the visit that is already O(n). No choice is quadratic.

### 11. Safety, equivalence and tests

- **Memory safety:** rule 2, in both backends. The C backend never dereferences a handle without its checks, and its other loads are at offsets within a layout the check has confirmed.
- **Reference counting and in-place updates:** unchanged rules over different cells. Raw cells are never counted.
- **Bounds:** list and text bounds checks are unchanged; packed lists check the same index.
- **Memory budget:** objects and packed lists are allocated through the same allocator, which the budget counts (ADR 0061). Per object, the bytes held change as follows; the implementation measures each kind with `held()` against today's runtime, in a test:
  - a slot goes from about 88 bytes (a count and an `Option<Object>`, whose largest variant is a handler instance) to 32;
  - a record, variant or tuple of f fields goes from a slot plus a `Vec` of capacity rounded up to a power of two, to a slot plus one allocation of 8f bytes: fewer bytes;
  - a packed list of n elements of w bytes: from 8n to wn plus a header;
  - an object whose payload lives today inside the slot's enum with its own allocation (a promoted integer's digits, a text's bytes, a map's tree) keeps that allocation, and adds at most one allocation for the payload's fixed part, about 32 to 72 bytes with its allocator header, against the 56 bytes the slot saves: within a few bytes of today, either way;
  - the first segment of the table holds 16 slots (segment k holds 2^(k+4)), 512 bytes, where today's `Vec<Slot>` grows by doubling and holds up to twice its live slots.
  So the budget sees fewer bytes for records and packed lists, and about the same for other objects. The claim is not "never more" for every program: a program dominated by promoted integers or texts may hold a few bytes more per object. A test runs a minimal budget (1 MiB) on programs of each kind, and the equivalence suite's programs with today's tightest budget that passes, in both runtimes, before rule 2 lands.
- **Equivalence:** the equivalence suite (`spec/16 §5`) runs every example in both backends against the interpreter. The implementation adds cases at each boundary of rule 4: an `I64` and a `U64` beyond 63 bits through a generic function, a closure, a map key, a packed list, rendering and JSON; and a record with raw and word fields through equality, ordering, map keys, rendering, JSON, a task's fork and join, and an in-place edit.
- **Sanitizer gate:** a native test, built with `-fsanitize=address` in the C backend's sanitizer gate (ADR 0106), grows the slot table across many segments inside a loop that holds a handle and reads its fields between allocations; holds a field read of a packed list across an `append` that moves its storage; and frees and reuses slots, with the same layout and with another, behind stale handles. It must run clean, with every stale read counted as a fault and none answered from the new object.
- **The same cases in the Cranelift backend:** the equivalence suite gains native tests that hold a packed-list read across an `append` that moves its storage, read a record's fields across allocations that add segments, and use stale handles after reuse with the same layout, so the debug backend's lowering is held to rule 2 as the C backend is.
- **Layout assertions:** the static assertions of rule 2 compile in both the runtime and the generated header, and a test checks that both report the same sizes and offsets.
- **Scaling tests:** construction and field reads at 10^5, 10^6 and 10^7 records, and a packed list at the same sizes, stay within a fixed ratio per element, and count allocations instead of timing where they can (as ADR 0102's does).

### 12. Order of work

The decision is implemented in steps, each its own pull request with the equivalence suite green: rule 1 with rule 4 (raw scalars and boxing), then rule 6 (multiple values), then rules 2 and 3 (one object, inline access), then rule 5 (packed lists). Each step is useful alone, and each can be measured with the kernels of the Evidence.

## Evidence

Three kernels, each written in Una and as two or three C programs that emulate today's layout ("boxed") and this design's ("layout", with a pointer; "indexed", with rule 2's checked handle into a segmented table). The C programs isolate the layout, so the comparison does not depend on either backend's code generation. The kit (Una packages, C sources, `prepare.sh`, `bench.py`) is committed with this ADR in `docs/adr/evidence/0107/`.

- **k1, records.** A loop of 5,000,000 iterations that builds a `Point(x: I64, y: I64)` and sums its fields with `wrapping_add`.
- **k1c, records with a call between reads.** k1 with a runtime call (as a budget check) between the two field reads, in C only: the second read can share neither the check nor the address, the case where rule 2 costs most.
- **k2, packed bytes.** A `List[U8]` of 2,000,000 elements built by `append`, then folded by FNV-1a over `U64` with `bit_xor` and `wrapping_mul`.
- **k3, loop state.** A loop of 10,000,000 iterations whose two `Int` state items are carried across iterations.

Method, as ADR 0106's measurements: each program is built outside the timing; every variant of a kernel must print the same output; one discarded warm-up round; then 15 interleaved rounds, timed with a monotonic clock, on a quiet machine. C is compiled with `cc -O2 -fwrapv -fno-strict-aliasing -fno-delete-null-pointer-checks`. Medians, with the minimum and maximum:

Measured on 2026-10-15, 03:43 to 03:45 UTC, on an Apple M1 Max (10 cores), macOS 26.6.2, Apple clang 21.0.0, on a quiet machine, with `una` 0.3.14 built in release mode from `main` at 56bfcc1d. Every variant of a kernel printed the same output. Seconds, medians of 15 rounds, with the minimum and maximum:

| Kernel | Variant | Median | Min | Max |
|---|---|---|---|---|
| k1 | C, today's layout ("boxed") | 0.1554 | 0.1551 | 0.1607 |
| k1 | C, pointer ("layout") | 0.1325 | 0.1142 | 0.1364 |
| k1 | C, checked handle ("indexed") | 0.1524 | 0.1341 | 0.1593 |
| k1 | `una build`, today | 2.8011 | 2.7462 | 2.8891 |
| k1c | C, boxed | 0.1573 | 0.1560 | 0.1642 |
| k1c | C, layout | 0.1331 | 0.1160 | 0.1440 |
| k1c | C, indexed | 0.1544 | 0.1361 | 0.1621 |
| k2 | C, boxed | 0.0128 | 0.0125 | 0.0144 |
| k2 | C, packed ("layout") | 0.0062 | 0.0061 | 0.0069 |
| k2 | `una build`, today | 2.1793 | 2.1578 | 2.2680 |
| k3 | C, boxed (heap tuple) | 0.3043 | 0.3028 | 0.3094 |
| k3 | C, registers ("layout") | 0.0128 | 0.0126 | 0.0140 |
| k3 | `una build`, today | 1.4848 | 1.4753 | 1.4994 |

What the numbers say:

- **Records (k1).** All three C variants allocate one record per iteration, and the allocation dominates: the inline access of rules 2 and 3 gains little over today's layout emulated in C (0.152 against 0.155 s). The gain of rule 3 is in what the emulation leaves out (next point). Rule 2's checked handle costs about 15% against a raw pointer (0.152 against 0.133 s), with its slot table and checks: more than the earlier estimate of "a few percent", and it stays, for memory safety (Alternative A). A runtime call between the two reads (k1c) adds almost nothing.
- **Packed bytes (k2).** Rule 5 halves the time of the C emulation (2.1x), with an eighth of the memory.
- **Loop state (k3).** Rule 6 removes a heap tuple per iteration: 24x against the emulation.
- **Today's executable is far slower than the emulation of its own layout**: 18x on k1, 170x on k2, 5x on k3. The emulation calls a few out-of-line functions per operation. Today's runtime borrows its heap through a `RefCell` on every call, checks the call depth and budget, and converts every fixed-width method through an arbitrary-precision integer. So the layout of this ADR is only part of the distance to parity: most of the rest is the code each operation runs, which the optimized backend (ADR 0106) and the inline lowering of rules 1 to 6 address together. The Evidence does not separate the two shares; the implementing pull requests of rule 12 measure each step with these kernels.
- **The C numbers are not Una numbers.** The gains above (2.1x packed, 24x registers) are those of the layout in C. They show in Una's executables only once a backend emits that code, which for the optimized backend is #522 (ADR 0106). Until then, a rule of this ADR implemented in the Cranelift backend is measured on its own, with these kernels.

The C "boxed" variants understate today's cost, as the table shows: they model a fixed-width method as an out-of-line call on a tagged word, where the runtime converts through an arbitrary-precision integer, and a runtime call as a plain function call.

## Against the Gate 2 performance bar

Gate 2's performance bar is parity with Rust on the benchmark set: a geometric mean of at most 1.1x Rust's time, no program above 1.5x, and memory at most 1.2x. This design is a step toward it, not the whole way. For each decision that keeps a cost Rust does not pay, its expected cost against the bar, and which later item is meant to remove it. The estimates are from the cost model; the Evidence measures what the kernels can, and the rest is stated as expectation, not as a result.

| Decision | Cost kept against Rust | Expected effect on the bar | Meant to remove it |
|---|---|---|---|
| `Int` stays a tagged word that promotes (rule 1, ADR 0106) | an overflow branch and a tag adjustment per operation; promotion is rare | up to about 1.3x on loops of unrefined `Int` arithmetic; near parity where code uses `I64` or a refinement | #737: a range the verifier proves makes `Int` a plain machine integer (`spec/16 §4` rule 2) |
| checked handles (rule 2) | per first field read of a handle after a call: 1 `clz`, 3 to 4 loads, a bit test and 3 compares | measured: about 15% against a raw pointer on k1 and k1c, which allocate a record per iteration (0.152 against 0.133 s); a call between reads adds almost nothing. The C compiler cannot hoist the check out of a loop that stores through an `int64_t *` (an in-place field edit), since under `-fno-strict-aliasing` the store may alias the slot. This fits Gate 2's 1.1x geometric mean only if allocation-bound, record-heavy programs are a minority of the benchmark set, or if the rest of such a program runs faster than Rust: an assumption, stated, not shown | kept for memory safety (Alternative A). If it binds, hoisting the generation and layout check to once per handle per loop iteration when no runtime call intervenes is a later elision item, with #737, not this ADR's |
| a heap object per record (rules 2, 3; regions deferred) | an allocation, a slot and reference counting for every record, where Rust keeps short-lived structs on the stack | **the largest gap**: likely above 1.5x on kernels that build many small short-lived records, as k1 does | #750: small records without a heap object, by escape analysis or regions (rule 8, Alternative D) |
| the uniform word at generic and closure boundaries (rule 4) | boxing per crossing, and a call through a function pointer that blocks inlining | likely above 1.5x on hot `map`, `fold` or `filter` over fixed-width elements with a lambda, where Rust inlines the iterator chain; none for `for` loops, which have no closure | #752: call-site specialization of the prelude's higher-order functions, with #522 |
| reference counting (unchanged, `spec/16 §4` rule 1) | a non-atomic increment and decrement per shared use | about 1.0 to 1.2x on pointer-heavy code | borrow inference already removes most; #737 does not touch it |
| capabilities passed explicitly (unchanged) | an extra argument per call | small | #738 |
| 64-bit cells, a slot and an allocator header per record | memory | **above 1.2x** for a `List[Point]` of small records: about 64 bytes per `Point(x: I64, y: I64)` (32-byte slot, 16 bytes of cells, about 16 of allocator header) against Rust's 16 in a `Vec<Point>`, about 4x | #751: records stored inline in a list's elements, which value semantics allow since no element is aliased; with packed fields (Alternative E) |

So, plainly: with this ADR, #737, #738 and #522, parity is plausible for loops over fixed-width and refined integers, packed lists and loop state, which is what k2 and k3 exercise. It is **not** plausible for programs that build many small records, or keep large lists of small records, or run hot higher-order functions over closures: they need escape analysis or regions, records inline in lists, and per-call-site specialization of the prelude's higher-order functions. Those three are design work of their own, each with safety arguments as long as this one's: #750, #751 and #752.

**Known gap that blocks the memory bar.** Under this ADR alone, every record element of a list is its own object, so a `List[Point]` costs about 4x a Rust `Vec<Point>`, and any list-heavy program of the benchmark set fails the 1.2x memory margin. This is not left to the Gate 2 measurement to discover: #751 (records stored inline and contiguous in a list's elements, accessed by the list's handle and an index with no per-element slot, as a packed list of rule 5 stores raw elements) is the item that meets it, at about N × 16 bytes plus one header for N `Point`s. Until #751 is decided and implemented, Gate 2's memory criterion cannot pass on such programs.

## Consequences

- Record-heavy and fixed-width code no longer pays a runtime call per access, and the C backend of ADR 0106 can compile field access, fixed-width arithmetic and loop state into plain C.
- Memory use falls for records and packed lists, so the budget binds later there; for other objects it stays within a few bytes per object of today (rule 11).
- The runtime's generic operations need a layout descriptor for every object, and packed lists need a second element path. Both are mechanical, but every runtime operation over data is touched once.
- Generated code reads the slot table directly. Because segments never move and every access starts again from the handle, there is no cached base to reload, and no invariant that each call site must keep. The cost is one `clz`, one directory load and the generation compare per access, which k1's "indexed" variant includes.
- `spec/18 §7` changes: a fixed-width value is a raw machine integer outside generic positions. The representation stays unobservable.
- Regions, field packing, and passing small records by value are deferred, each with its reason above.

## Alternatives considered

**A. Handles become pointers to the object.** One `clz`, two loads, a bit test and three compares fewer per access (k1 "layout" against "indexed"). Not chosen: a stale or corrupt handle would read freed or foreign memory, a reused slot would answer for a stale handle, the C backend's memory safety would depend on the correctness of its own output, and the runtime would need `unsafe` beyond `ffi.rs` to follow pointers. The checks of rule 2 cost about 15% on k1 against a pointer (Evidence); this ADR pays it for memory safety.

**B. Monomorphize generic code per representation**, so a `List[U8]` passed to `map` needs no boxing. Not chosen: it breaks the single compiled copy of ADR 0062 rule 11 and ADR 0066, and code grows with instantiations. Rule 4's boxing costs O(1) per crossing.

**C. Keep fixed-width values tagged and only inline their methods.** Simpler, and it removes the big-integer conversion. Not chosen alone: `I64` and `U64` would still need a 63-bit check on every result, and packed lists and raw record cells need the raw form anyway.

**D. Pass records by value as C structs.** Saves an allocation for short-lived small records. Not chosen: it splits a value into a stack copy and a heap copy whose counts and in-place updates would need a second set of rules, and ADR 0106 asks for one explicit convention. Escape analysis for small records can come with regions (rule 8).

**E. Pack record fields at their own widths.** Saves memory on records with several narrow fields. Deferred (rule 3): every runtime walk would need per-field offsets, and the gain is small next to the call and allocation costs removed here.

Note (2026-10-16): `F64` (ADR 0114) has a raw representation: a raw cell marked `F64`, a packed list with its own layout id, and a boxed 8-byte object at a uniform position. Every stored `F64` is canonical (ADR 0114 rule 6.1), so rule 3's comparison of raw cells as integers is `==` for `F64` cells; their order is the totalOrder key, never the signed integer.

## Note (2026-10-31): read through ADR 0106's amendment (#1311)

ADR 0106's amendment of 2026-10-31 withdraws the C-emitting backend: the release path of `una build --release` is Una's own code generation over Core IR, under that amendment's requirements RP-1 to RP-10. No rule of this record changes, and rules 1 to 7 bind the release path as they bind Cranelift (RP-2, RP-7). Its C passages read through that amendment: the Target line and the Context (an optimized backend "that emits C"), rule 1's and rule 11's "C backend", rule 2's "C without undefined behavior" and cross-language link-time optimization (the release representation, defined at every input, RP-5), rule 2's generated header and `_Static_assert` and rule 11's layout-assertion test (the layout facts asserted on the runtime's side and in the code generator and tested against each other, RP-7), rule 6's C locals and returned struct, rule 7's "C signatures" and C type names (the release path's calling convention, with machine types of those widths), rule 11's sanitizer test over the C backend (OQ-8, #1307), the Evidence's "once a backend emits that code", the Consequences and Alternative D. The C programs of the Evidence (`docs/adr/evidence/0107/c/`) stay measurement records that `una` never builds. `docs/plan/c-emission-inventory.md` lists each passage by line.

## Amendment (2026-12-20): `Option` of a word-sized type off the heap, and inline `at` and `or_else` (#3161)

- Amends:
  - rules 1, 3, 4, 5, 6, 7 item 3, 9, 11 and 12 of this record;
  - `spec/16 §4` rule 1;
  - ADR 0108, through a dated note on Alternative C.
- Status:
  - Accepted (2026-12-20) by the Owner, decision 127. Records #3161. Written on 2026-12-20.
  - Context: Owner decision 126 of 2026-12-20 sets the pace of the v0.6.x work. Decision 90 item 4 says security is not traded for speed.
  - The accepted text of this record above this amendment, and its notes, do not change. Where they differ, this amendment governs.
  - No edition changes. The representation is not observable (`spec/16 §4`).
  - No program output, failure or trace changes, with one exception. Where the stack budget binds before `--max-depth`, U6003 can fire at a smaller depth (rule 3a, "The memory budget and the stack"). ADR 0108 calls this "a known risk of regression, not a non-change" (0108:89, :189). ADR 0102 rule 7 says the same of frame size (0102:68).
- Issue: #3161. Related: #3162 (the inline comparison), #1497 (rule 6), #1982 (the allocation counter).
- Line cites: `:N` is line N of this record; `0108:N` is line N of ADR 0108, and so for other ADRs by number; `spec/16:N` is line N of that chapter. `values.rs` and `ffi.rs` are in `crates/una-rt/src/`, and `lower.rs` is in `crates/una-codegen/src/`. Every cite is a line of `main` at commit e9ad01a5e, where this amendment was written.

**Why.**
- #3161 reports a Levenshtein baseline (una-bench#60, 2026-12-12, Una 0.5.5). Native Una ran it about 310x slower than Rust.
- The profile in #3161 shows:
  - calls to `una_rt_at`: about 12% of the samples;
  - releasing values: about 45%, a large share of it the `Some` objects that `at` makes;
  - the system allocator: 43% of the leaf time.
  - These figures are the card's. This amendment does not reproduce them.
- Today each read of `xs.at(index: i).or_else(default: 0)` costs:
  - a `BigInt` for the index (values.rs:796, :3396);
  - a heap object for `Some` (values.rs:2779-2783);
  - a runtime call for `or_else` (values.rs:3583);
  - a release.
- Rule 3 alone (:87, "Construction is one allocation") would still leave one allocation per read. ADR 0108's Gate 2 table gives "variants with payloads, generic kinds (`Option[Point]`)" "ADR 0107's costs" (0108:179). It says the decision "does not close it for `Option` or `Result`" (0108:182).
- ADR 0108 deferred variants with payloads (0108:36, Alternative C at 0108:199), because `Option[Point]` "is a generic kind, whose single compiled copy (ADR 0062 rule 11) needs it boxed anyway."
- This amendment applies ADR 0108's method to one case: an `Option` whose payload is one word, at a position where its type is concrete. The value is unboxed there. It is boxed wherever it meets a uniform position. Generic code is not touched.

**The change.**

1. **Rule 1, the table (:53), and the sentence at :43.**
   - **Old (:53):** "`Text`, `List`, `Map`, closure, record, variant with a payload, tuple | handle (rule 2) | 64 bits".
   - **Reads:** "`Text`, `List`, `Map`, closure, record, variant with a payload, tuple | handle (rule 2), except an unboxed option (rule 3a) | 64 bits".
   - **A new row after :53:** "`Option[S]` with `S` in rule 3a's set, at an unboxed position (rule 3a) | unboxed option: a tag, a payload and a companion | three values of 64 bits at most".
   - **Old (:43):** "The lowering decides it from the type alone, so the Cranelift backend and the C backend derive the same one."
   - **Reads:** "The lowering decides it from the type alone. For an unboxed option of rule 3a, it decides from the type and the position, as ADR 0108 does for a flat record (0108:21, :50). So both backends derive the same one."

2. **A new rule 3a, after rule 3 (after :91).**

   > **3a. Options of word-sized values off the heap.**
   >
   > - **Which types.** `Option[S]`, where `S` is one of:
   >   - `Int`, refined or not (:47). The form depends on the type, not on the value's size. A promoted `Int` is a payload too: a handle in a word.
   >   - `I8`, `I16`, `I32`, `I64`, `U8`, `U16`, `U32` or `U64`, refined or not;
   >   - `Bool`;
   >   - a measured type (ADR 0104) whose magnitude is one of these (:51).
   >
   >   Other types are not in the set. That includes `Decimal`, `F32` and `F64`.
   >   The type must be **concrete**: it names no type parameter at the position being lowered. Inside a generic body, `Option[T]` stays a word (rule 4), as before.
   > - **The form.** An unboxed option is three values:
   >   1. the **tag**: 0 for `Some` and 1 for `None`. It is the variant's index, the same index that the immediate `(index << 1) | 1` encodes.
   >   2. the **payload**: under `Some`, the value in the representation the lowering gives `S` at that point. Today that is a word (lower.rs:162-164; `spec/18 §7`). Once rule 1 lands, it is rule 1's raw form. Under `None`, the payload is 0, and it is never read, retained or released.
   >   3. the **companion**: 0, or a handle to an object of rule 3's `Option` layout that holds the same value.
   > - **Unboxed positions:**
   >   - a local, and an item of a loop's state (rule 6);
   >   - a parameter or a result of a function whose type for it is concrete. It is passed and returned as its three values (item 6);
   >   - the result of the inline `at` of rule 5a, and the operand of the inline `or_else`;
   >   - the scrutinee of `is_some`, `is` and `when`.
   > - **Uniform positions.** An unboxed option is **boxed** at each of these:
   >   - a generic function or kind, and a closure's environment;
   >   - a handler's cells;
   >   - a list or map element, and a field of a record or variant. Each is a word cell, as ADR 0108 stores a flat field (0108:46);
   >   - a failure's payload (:141; `spec/16 §4` rule 3);
   >   - a task's copy at the fork and the join;
   >   - a value that the runtime renders, compares, orders, uses as a map key or encodes as JSON.
   > - **Functions used as values.** A function with a parameter or result of this rule that is used as a value is reached through an adapter. The adapter unboxes, calls and boxes, as for a raw parameter (:100).
   > - **Reading the tag.** `is_some`, `is` and `when` read the tag value directly. A `Some(x)` arm binds the payload, borrowed from the option. Nothing is boxed.
   > - **Boxing.**
   >   - With a companion, boxing retains the companion.
   >   - At the last use of a value that owns its companion, boxing moves it instead.
   >   - A borrowed companion is always retained, never moved (0108:55).
   >   - With no companion, boxing makes one object of rule 3's `Option` layout. It is the object that rule 3 makes for that value. A raw payload is boxed by rule 4, canonically (:98). The new object becomes the companion.
   >   - So a value is boxed at most once.
   > - **Unboxing** a word into an unboxed position. It happens only after rule 2 lands (rule 12, step B).
   >   - The word `NONE` is `None`.
   >   - Any other odd word is an internal fault. The run aborts, as under :99.
   >   - An even word is read through rule 2's checked read of its tag and cell 0.
   >   - A failed read is an internal fault. An object that is not `Some` with one cell is also an internal fault. Neither ever reads as `Some`.
   >   - A raw payload is unboxed by rule 4, which fails closed (:99). A word payload is retained.
   >   - The word becomes the companion. It is retained when the code borrowed it (0108:50).
   >   - So reading an option from a list or a field, and passing it to generic code, is a retain, never an allocation.
   > - **Counts.**
   >   - A payload that is a word is counted, as cell 0 of the object would be. That includes a promoted `Int`, `I64` or `U64`. A payload is never counted only when it is in rule 1's raw form (:181).
   >   - Borrow inference (`spec/16 §4` rule 7) applies to each value separately: the payload and the companion (0108:82).
   >   - At the option's last use, the lowering releases what the option owns, or moves it. That is the payload under `Some` when it is a word, and the companion when it is not 0.
   >   - An unboxed option is never edited in place. A new option is three new values. The old companion is released when it is owned.
   >   - On a failure, the callee releases the payload and the companion that it owns. The caller never reads the result slots of a failure (:132; 0108:83).
   > - **Tasks.** A companion is a handle of its thread's heap. It never crosses a fork or a join (0108:61).
   >   - Boxing for a task's capture retains and never moves (`spec/16 §4` rule 7, spec/16:73).
   >   - The runtime copies the boxed form. The other task receives a word of its own heap. If it unboxes it, that word becomes its companion.
   > - **Never more allocations than rule 3.** On every path, a program allocates no more `Option` objects than under rule 3:
   >   - Rule 3 allocates once at each `Some` construction.
   >   - An unboxed option allocates only at its first boxing without a companion.
   >   - An option unboxed from a word never allocates when it is boxed again.
   >   - The allocation tests (rule 11) check this.
   > - **Canonical results.** Boxing makes the object that rule 3 would make. So the runtime's equality, ordering, rendering, JSON, map keys and copies see the same value. To compare two unboxed options of the same `S` without boxing them:
   >   1. compare the tags in their index order;
   >   2. then, under `Some`, compare the payloads under `S`. Raw payloads compare as integers of `S`. Words compare through the runtime's comparison of words.
   >
   >   This is the order of ADR 0108's comparison of unboxed cells (0108:73). #3162 emits this comparison inline. Until it does, `==` on two unboxed options boxes both, and the runtime compares the boxed forms.
   > - **The lowering never mixes the forms.** The lowering never passes an unboxed option's tag, payload or companion where a word of type `Option` is expected. It never applies the variant-tag test (lower.rs:3678-3686, which reads any odd word as a variant without a payload) to a payload. Rule 9 adds debug assertions for this (item 7).
   > - **The memory budget and the stack.**
   >   - The heap budget sees fewer bytes. An option that is never boxed costs no heap bytes. A boxed option costs what rule 3's object costs.
   >   - A frame grows by at most 16 bytes for each unboxed option live across a call: three values instead of one handle.
   >   - Where the stack budget binds before `--max-depth`, U6003 can then fire at a smaller depth (0108:89; 0102:68). This is a known risk of regression, not a non-change.

3. **Rule 3, generic kinds (:91).**
   - **Old:** "A generic kind (for example `Option[T]`, `Result[T, E]`) has one layout for all its instantiations, with a word cell for each field whose type mentions a parameter. Its code stays compiled once."
   - **Reads:** the same two sentences, followed by: "Every heap object of the kind has this layout. Rule 3a adds a form off the heap, for an `Option` of a word-sized type at an unboxed position only. That form is boxed to this layout wherever it meets a uniform position."

4. **Rule 4, the uniform word (:95).**
   - **Old:** "Generic functions, generic kinds' parameter fields, closures and the runtime's generic operations (`map`, `fold`, `sort`, a map's keys and values, `{x}` rendering) keep the uniform word of today: ADR 0062 rule 11 and ADR 0066's single compiled copy do not change."
   - **Reads:** the same sentence, followed by: "An unboxed option (rule 3a) is boxed where it meets any of them. It is unboxed where a word of a concrete `Option` type meets an unboxed position. Rule 3a's boxing, unboxing and adapter are added to this rule's conversions."
   - Rule 4's list of heap objects that hold words only (:105) does not change. An unboxed option is not a heap object. Its boxed form is an object of rule 3.

5. **A new rule 5a, `at` and `or_else` at a concrete site (after rule 5, after :120).**

   > **5a. `at` and `or_else` inline.** This rule covers a call of the prelude's `at[T]` (`spec/14 §1`) whose `T` is concrete and in rule 3a's set. At such a call, the result is an unboxed option. The lowering emits the read instead of a call to `una_rt_at`.
   >
   > - **The index.** A tagged `Int` index is untagged first. A negative index then fails the unsigned compare, as rule 5 says (:113). An index that is not tagged (a promoted `Int`) goes to today's runtime path. It is never truncated.
   > - **The read before rules 2 and 5 land (step A).**
   >   - One runtime call returns two words: whether the index is in bounds, and the element.
   >   - Compiled code already returns two words this way, through `Returned` (ffi.rs:855-866). The lowering already imports signatures with two results (lower.rs:2606-2607, :3483-3484).
   >   - The two-word return is checked on each target, as `together_two_words` checks `Returned` (ffi.rs:860).
   >   - The call makes no object. Its index test is today's, but it reads a tagged index with no `BigInt`.
   >   - It returns the element with one reference, which the caller owns, as `some` takes one today (values.rs:2778-2781). Under `None` it returns 0.
   > - **The read after rules 2 and 5 land (step C).**
   >   - It is rule 5's checked access (:113): rule 2's handle checks with the list's layout id, then `i < length`, unsigned.
   >   - It applies to a packed list and to a list of words. Rule 5 gives a list of words its own layout id (:111).
   >   - A word element is retained, so the option owns its payload.
   >   - A failed handle or layout check goes to today's runtime path. That path counts the fault and answers as today (:73).
   > - **The bounds compare is the result.** By `spec/14` (spec/14:26, :77), `at` is `Some` of the element when `0 <= index < xs.len`, and `None` otherwise. The compare decides the tag. So no proof can elide it, and it stays in every build. ADR 0112 does not change: memory-safety checks, inline and runtime bounds included, "stay, always" (0112:46).
   > - **`or_else`.** At a call of `or_else[T]` whose `o` is an unboxed option:
   >   - The result is the payload under `Some`, and `default` under `None`. A select replaces the call.
   >   - The result holds one reference, as the result of `una_rt_or_else` does today. The operand that is not chosen is released at its last use.
   >   - `default` is evaluated before the call whatever `o` is, as `spec/14` (spec/14:85) requires. The select does not change that order.
   > - **Generic sites do not change.** In a generic body, or where `T` is not in rule 3a's set, the lowering keeps calling `una_rt_at` and `una_rt_or_else`.
   >
   > **Why this is not a second compiled copy.**
   > - `at` and `or_else` are built-ins of the prelude. The runtime implements them in `una-rt` (lower.rs:3825, :3831). They are not Una functions that the compiler compiles once.
   > - The lowering already expands some built-ins at their call site, for example `is_some` and `is_ok` (lower.rs:3769-3772). Rule 5 (:113) already specifies an inline index read. It is not implemented on `main` when this amendment is written.
   > - Expanding a **first-order** built-in at a site whose types are concrete compiles no Una function twice. So ADR 0062 rule 11 (0062:69), ADR 0066 (0066:24, :93) and Alternative B of this record (:270) hold.
   > - Higher-order built-ins (`map`, `fold`, `filter`, `first_where`) are not covered here. Their call-site specialization stays with #752 (:248).
   > - Whole-program monomorphization stays with #2572, under its own decision.

6. **Rule 6 (:126) and rule 7 item 3 (:140).**
   - Rule 6: a loop's state carries an unboxed option as its three values, in block parameters.
   - This amends rule 7 item 3, which passes every variant by handle. An unboxed option is passed and returned as its three values, by value, in the result struct of rule 7 item 4. ADR 0108 made the same change for flat records (0108:45).
   - On a failure, rule 3a's "Counts" applies (:132; 0108:83).

7. **Rule 9, debug checks (after :159).** At each boxing and unboxing, and at each use of the tag, a debug build asserts:
   - that the tag is 0 or 1;
   - that the payload is 0 under `None`;
   - at a boxing with a companion, that the companion holds the same tag and cell 0 as the value, and that it passes rule 2's checks (as 0108:101);
   - at an unboxing, that the word is `NONE` or a live `Some` object with one cell.

   So a lowering bug fails a test and does not compute silently (:159).

8. **Rule 11, tests (after :194).** The equivalence suite (`spec/16 §5`) gains cases where an unboxed option:
   - crosses each uniform position of rule 3a and comes back;
   - is rendered (`{o}`), compared, ordered, used as a map key and encoded as JSON, both unboxed and boxed;
   - is captured by a closure, and copied into a task at the fork and the join;
   - is the payload of a failure, and leaves a loop on a failure;
   - is the parameter or result of a function that is used as a value (the adapter);
   - is matched by `when`, `is` and `is_some`;
   - comes from `at` with an index of -1, 0, `len - 1`, `len`, 2^62 - 1, 2^62, -2^62 and -2^62 - 1. Of these, 2^62 and -2^62 - 1 are promoted, and 2^62 - 1 and -2^62 sit at the tagged edge;
   - is an `Option[Int]` with a promoted payload, read by `at`, then kept across a `set` in place at that index (`spec/16 §4` rule 7, spec/16:72), then used;
   - is an `Option[I64]` or `Option[U64]` with a payload beyond 63 bits that crosses into generic code. This makes two allocations at its first boxing: the promoted integer (rule 4) and the `Option` object (rule 3a). That is as many as rule 3 makes at construction;
   - is nested: `Option[Option[Int]]`. The outer type is not in rule 3a's set, so it stays a handle. The inner option is boxed in it.

   A **frame test** is added, as in 0108:127. A recursion that carries unboxed options reaches the same `--max-depth` as with boxed ones. Where the stack budget binds, the worst case is measured and reported as a number.
   The allocation tests are in item 12.

9. **`spec/16 §4` rule 1 (spec/16:59).**
   - **Old:** "**Values.** Heap values (records, variants with payloads, lists, `Text`, arbitrary-precision integers, closures) are reference counted, non-atomically."
   - **Reads:** the same sentence, followed by: "(v0.6, ADR 0107 amendment of 2026-12-20, #3161.) An `Option` of `Int`, of a fixed-width type or of `Bool`, at a position where its type is concrete, MAY be held outside the heap. Wherever it meets a uniform position (a generic position, a list or map element, a field, a closure, a failure's payload, a task copy, or the runtime), it is a heap value. The native backend adopts this layout in steps (ADR 0107 rule 12, as amended); until a step lands, the values it covers stay heap values."
   - `spec/16` marks later additions "inline by version or edition" (spec/16:3), as in "(v0.2, ADR 0065.)" (spec/16:70).
   - The rule's sub-items (spec/16:60-62) do not change. Rule 6 (spec/16:70, the copies at a task's fork and join) does not change: a task copies the boxed form.

10. **A dated note on ADR 0108, after Alternative C (0108:199).**
    > Note (2026-12-20): ADR 0107's amendment of 2026-12-20 (rule 3a) takes up Alternative C for one case: an `Option` of a word-sized type, at a position where its type is concrete. For that case only, :33, :96, :179, :182, :191 and this alternative read through that amendment. Everywhere else they stand.
    > - That case does not need #752. It covers concrete sites only, and it boxes the value at every uniform position, so the single compiled copy (ADR 0062 rule 11) is kept.
    > - `Result`, `Option` of a record such as `Option[Point]`, and variants of user kinds stay deferred, as this alternative and :182 say.

11. **Rule 12, the order of work (:198).** Each step is its own pull request, with the equivalence suite green.
    - **Step A.** It needs none of rules 2, 3, 5 and 6, and none of ADR 0108's machinery.
      - `at` reads a tagged index with no `BigInt`.
      - Rule 5a uses the runtime read that returns two words.
      - The `or_else` is inline.
      - An `at` result stays unboxed only in a local of one function, and only when every use of it is an unboxed use: the inline `or_else`, `is_some`, `is` or `when`, or `==` once #3162 emits its inline form. It has no companion.
      - Otherwise the lowering boxes it at the `at`: one allocation, as today.
      - No word is unboxed in step A. So step A never allocates more than today, and it adds no companion before rule 2.
    - **Step B.** It comes after rule 2, rule 6 (#1497) and ADR 0108's steps (0108:131).
      - It brings rule 3a in full: companions, loop state, parameters and results, and unboxing from words.
      - This is new lowering work. Today a binding is one Cranelift value (lower.rs:387).
    - **Step C.** It comes after rule 5: rule 5a's inline read.
    - **The release path.** It is not on `main` when this amendment is written. When it lands, it implements rules 3a and 5a under RP-2 and RP-7. The note at :280-282 binds rules 1 to 7 to it, and the Target line (:7) names both backends.

12. **The measurement (rule 11's scaling tests).**
    - **Kernels.** Each runs at 10^5, 10^6 and 10^7 iterations. The tests count allocations; they do not time.
      1. **k-at.** The `sum_pairs` of #3161 over a `List[Int]`: `xs.at(index: i).or_else(default: 0)` twice per iteration.
         - After step A: 0 `Option` allocations in the loop. The loop's state tuple still makes one allocation per iteration (lower.rs:1315-1322, :1340).
         - After rule 6 (#1497): **0 allocations in the loop.**
      2. The same over a `List[U8]` and a `List[Bool]`: the same counts.
      3. An option from `at`, passed to a generic function k times: **at most 1 allocation per iteration, whatever k.** After step A, that allocation is the boxing at the `at`. After step B, it is the first boxing.
      4. An option read from a `List[Option[Int]]` and passed to generic code: **0**. In step A it stays a word. In step B the word is its companion.
      5. `xs.at(index: i) == ys.at(index: j)` over a `List[U8]`: **0**, once #3162 emits the inline comparison of rule 3a.
    - **After each run,** `live()` is 0 after `main` returns, and `faults()` is 0.
    - **The counters.**
      - On `main` when this amendment is written, the runtime has `live` (values.rs:711), `copies` (:720), `snapshot_words` (:730), `fallbacks` (:736) and `faults` (:774). It has no allocation counter.
      - #1982 adds one: native operation counters per kernel (runtime calls, allocations, retains) as deterministic performance tests. It is planned for R0.6.0. It is not on `main` yet. It merges before step A's pull request, so the acceptance is measured, not asserted.
      - The acceptance of #3161 is the #1982 count of 0 allocations for an `at`+`or_else` loop over a `List[Int]`. Kernel 1 meets it after step A and rule 6.
    - **Time.** A later pre-registered run of the una-bench#60 workload, as the acceptance of #3161 says. This amendment does not predict its result.

**Cost.**

| Operation | Today (`main`) | Step A | Steps B and C |
|---|---|---|---|
| `xs.at(index: i)` on a `List[Int]` | 1 call, a `BigInt`, 1 object (a slot and a `Vec`) | 1 call, no object, no `BigInt` | step C, inline: a bit test, 1 `clz`, 3 compares, 3 to 4 loads (:168), then an unsigned length compare (:113). No call. |
| `.or_else(default: d)` on it | 1 call, 1 retain, then a release of the `Some` object | a select, no call | a select, no call |
| an option from `at`, into generic code | (already a word) | 1 allocation at the `at`, as today | 1 allocation at its first boxing, then a retain |
| an option read from a field or list, into generic code | 1 retain | 1 retain (it stays a word) | 1 retain (the companion) |

**Complexity.**
- Every operation keeps its order. `at` and `or_else` stay O(1) (spec/14:183, :195). Boxing and unboxing are O(1) per crossing.
- Space falls: an option that is never boxed costs no heap bytes. A frame grows by at most 16 bytes per unboxed option live across a call.
- No choice is quadratic.

**What does not change.**
- ADR 0062 rule 11 and ADR 0066: a generic function, a higher-order function and a constrained function are each compiled once.
- Rule 3's single layout for every heap object of a generic kind.
- Rule 2's handle checks; the list and text bounds checks (:182); the heap budget; and the debug counters (:157).
- ADR 0112: this amendment elides no check, in any build.
- The interpreter.
- `spec/14`: the meaning of `at` (spec/14:77) and of `or_else` (spec/14:85), and their costs (spec/14:183, :195).

**Known regression risk.** Frames grow by up to 16 bytes per unboxed option live across a call. Where the stack budget binds before `--max-depth`, a program at the edge of it can abort with U6003 where it ran before, as ADR 0108 states for flat records (0108:189). The frame test of item 8 measures it.

**Security.**
- No safety property changes. Every bounds compare stays, because it is the result of `at`. A failed handle or layout check takes today's runtime path (:73).
- Unboxing fails closed:
  - A raw payload is unboxed by rule 4 (:99), once rule 1 lands.
  - An odd word other than `NONE` is an internal fault (rule 3a).
  - A failed read is an internal fault (rule 3a).
- The new risk is a counting or lowering bug. Such a bug could hand over a payload or a tag where a word of type `Option` is expected, or leave a stale handle.
  - **After rule 2 lands,** such a word fails rule 2's checks, or it reads a live object of the expected layout and generation: memory safe (:60, :76).
  - **Before rule 2 lands (step A),** today's handle decode has no generation. `is_handle` is `word & 1 == 0 && word != 0` (values.rs:480). `slot` is `(word >> 1) - 1` (values.rs:486). A release build reuses a freed slot at once (`heap.free.pop_back()`, values.rs:508).
    - So an even word misread as a handle, or a stale one after a miscount, reads the live object in that slot, if there is one. That is memory safe, but it is a silent wrong value that can cross labels (:63).
    - Today's runtime also answers silently. `tag` gives 0, which is `Some`, for a dead handle or an object that is not `Data` (values.rs:1145-1149). `field` gives 0 in the same cases (values.rs:1110-1114). No fault is counted.
    - A misread odd word gives a wrong tag.
  - For this reason, step A has no companion and unboxes no word. Its new values are a tag, a payload that the runtime returns retained, and a select.
  - The guards in step A are:
    - the debug quarantine of freed slots (values.rs:506-510, #201);
    - the debug assertions of rule 9 (item 7);
    - the equivalence suite run in debug builds.
  - This is stated as a risk, not a proof.
- **Timing.** Timing and memory access patterns that depend on a `secret` index stay out of model (ADR 0120 IF8, 0120:643). ADR 0119 says "nothing in Una promises constant time (ADR 0116, Security)" (0119:626). This amendment claims no constant-time property, and it removes none.

## Amendment (2026-12-20): the order of work of rule 12 (Owner decision 135)

Rule 12's steps keep their content, and each stays its own pull request with the equivalence suite green. Their order changes in one point: rule 6 (multiple values) MAY land before, after or between the pull requests of rule 1 with rule 4, since neither depends on the other. Rule 6 carries each loop item in its representation of rule 1, which is today's word until rule 1 lands (rule 6). Rules 2 and 3 still come after both, and rule 5 after rules 2 and 3. The amendment of 2026-12-20 for #3161 is unchanged: its step B comes after rule 2, rule 6 and ADR 0108's steps, and its step C after rule 5.

## Amendment (2026-12-20): a run-wide allocation counter in every build (rule 9, Owner decision 141, #3107)

- Status: Accepted (2026-12-20) by the Owner, decision 146. Records Owner decision 141 of 2026-12-20, which accepted ADR 0148 (a per-function cost report for programs) with its design N1. Written on 2026-12-20 for #3107. The accepted text of this record above this amendment, its note and its earlier amendments, are unchanged; where they differ, this amendment governs.
- Issue: #3107.

**Why.** ADR 0148 counts the heap objects each function makes. Under its design N1, instrumented code reads one run-wide allocation counter of the shipped runtime at a function's entry, before and after each call, and at its exit, and credits each difference to the innermost function (ADR 0148 §9). The runtime every executable links must therefore keep that counter in every build, as it keeps `copies`. Rule 9 lists the counters the runtime keeps.

**The change.** Rule 9's first item gains a fifth counter:
- **`allocations`** is the number of objects the runtime allocates at `values::alloc`. It is counted in every build, release builds included, as `copies` is. It lives in the heap state beside `copies`, and the counts of task heaps are added in at the end of the run, as those of `copies` are.
- No program can read it: no capability, API or value exposes it (ADR 0148 §3.2). It changes no output, failure, trace or exit status.
- It reaches output only through an operator-requested cost report of an instrumented executable (ADR 0148), or through the debug counters of #1982, which MAY read it in a debug build.

**When it applies, and when it lapses.** ADR 0148 §8.3 measures this counter's cost in executables built without `--instrument-costs` on the una-bench frozen set, as the median ratio with its noise band against the commit before. If that cost shows above noise, ADR 0148's design N2 replaces N1, and this amendment does not apply: the shipped runtime then keeps no such counter, and plain executables pay nothing for the cost report. It binds from the #3107 implementation pull request.

**Cost.** O(1) per allocation, one increment, in every executable; one word of space per heap; O(T) at the end of the run to add in the T task heaps. No operation changes its order.

**What does not change.** Rules 1 to 8 and 10 to 12, and the other counters and the debug checks of rule 9.

## Amendment (2026-12-20, Accepted): exact code keeps words (rules 1 and 4, Owner decision 169, #3319)

- Status: Accepted by the Owner on 2026-12-21, decision 169. The accepted text of this record above this amendment, and its earlier amendments, are unchanged; where they differ, this amendment governs.
- Issue: #3319 (also #3351).

**The change.** Rule 1's "from the type alone" gains one exception. Code that computes integers exactly (`spec/18 §2`: the predicate of `checked`, `reflect` predicate bodies), and every function it calls directly or through other calls, keeps the word representation of rule 1's `Int` row for values of a fixed-width type. The lowering reaches such a function through a separate word-only entry, so other callers still use the raw representation. Rule 4's premise ("which the type system rules out") holds outside such code; inside it, no fixed-width value is unboxed.

**What does not change.** Every result, failure, trace and output, in both engines. Rule 9's checks. A closure, task or handler created inside such code is under the same rule.

**Cost.** A function reachable from exact code may also get a word-only entry. Since a function may already have a borrowed entry (`spec/16 §4` rule 7), it then has up to four entries, two more than today; the number of entries stays linear in the program. Raw speed is not available inside exact code.

## Amendment (2026-12-20): the values an `if` or `when` carries to its join (rule 6, Owner decision 148, #1497)

- Status: Accepted (2026-12-20) by the Owner, decision 148. The accepted text of this record above this amendment, and its earlier amendments, are unchanged; where they differ, this amendment governs.
- Issue: #1497.

**The change.** Rule 6's list gains a fourth kind of tuple: the values that an `if` or a `when` which updates bindings of its enclosing scope carries from each branch to the point where its branches join. They become multiple values, as a loop's state does: each branch passes them to the join as block parameters (Cranelift) or local variables (C), one per value, in its representation of rule 1, with no heap object.

**What does not change.** A tuple that the program builds as a value stays an object of rule 3. Retains and releases are those the tuple's fields had, so reference counts, updates in place, failures, outputs and traces are unchanged. The interpreter is unchanged. Rule 12's order is unchanged: this is part of rule 6.

**Cost.** One heap allocation fewer each time such an `if` or `when` runs, and k pushes and one release fewer for k values. Lowering stays linear in the size of the program.

## Amendment (2026-12-25): the size of a slot (rules 2 and 11, and the cost tables)

- Status: Accepted by the Owner on 2026-12-25 (decision 214). The accepted text of this record above this amendment is unchanged; where the two differ, this amendment governs.
- Issue: #736.

- Rule 2: "the cost is one slot of 32 bytes per 2^30 reuses" reads "the cost is one slot of 48 bytes per 2^30 reuses".
- Rule 11, memory budget: "a slot goes from about 88 bytes" reads "a slot goes from 80 bytes", and "to 32" reads "to 48". The slot is a `#[repr(C)]` head that generated code may read (count, mark, layout id, generation, storage address), followed by the owner of the storage, which only `una-rt` reads. Allocation and release of the storage stay in safe Rust.
- Rule 11, memory budget: the item that begins "an object whose payload lives today inside the slot's enum" is replaced by: "a text of ASCII bytes with no spare room, an `F64`, and an integer whose magnitude fits 64 bits keep their fixed part in the slot, and add no allocation; a text's bytes keep theirs. Any other text, a map, a closure and every other kind that this list does not name add one allocation for the payload's fixed part, 32 to 80 bytes, against the 32 bytes the slot saves: at most 48 bytes more per object than today;".
- Rule 11, memory budget: the first segment of the table takes "768 bytes", not "512 bytes".
- Rule 11, memory budget: "about the same for other objects" reads "up to 48 bytes more per object for some kinds".
- Rule 11, memory budget: "may hold a few bytes more per object" reads "may hold up to 48 bytes more per object".
- The cost table's row on 64-bit cells: "about 64 bytes per `Point(x: I64, y: I64)` (32-byte slot" reads "about 80 bytes per `Point(x: I64, y: I64)` (48-byte slot", and "about 4x" reads "about 5x".
- "Known gap that blocks the memory bar": "costs about 4x a Rust `Vec<Point>`" reads "costs about 5x a Rust `Vec<Point>`".
- Consequences: "for other objects it stays within a few bytes per object of today (rule 11)" reads "for some other kinds it takes up to 48 bytes more per object (rule 11)".
- Rule 2's checks, their order, the generations, the table that never moves, and every other rule are unchanged.

## Amendment (2026-12-25): the order of rule 2 and of the inline read of a list of words (rules 5, 5a, 6 and 12)

- Status: Accepted by the Owner on 2026-12-25 (decision 214). The accepted text of this record above this amendment is unchanged; where the two differ, this amendment governs.
- Issue: #736.

- Rule 2 MAY land before the rest of rule 1 with rule 4 (#3317, #3320, #3336) and the rest of rule 6 (#3379), which it does not depend on. Rule 3 still comes after rule 1 with rule 4, and after rule 6.
- For a list of words only, step C of rule 5a (the inline read of `at`) MAY land after rule 2 and before rules 3 and 5. The loops of `fold`, `map` and `filter` over a list of words MAY use the same inline read.
- Until rule 5 lands, every list holds words, whatever its element type, and counts here as a list of words.
- For this, a list of words takes with rule 2 what rule 5 gives it: its fixed layout id, and the storage header with its length and its capacity.
- The read runs rule 2's checks and rule 5's bounds check, in their order. An item that is a handle is read by the runtime, as today.
- Step C for packed lists still comes after rule 5. The rest of the order is unchanged.

## Amendment (2026-12-25): rule 6, "On a failure", and lent arguments (#3387)

- Status: Accepted by the Owner on 2026-12-25 (decision 214). The accepted text of this record above this amendment is unchanged; where the two differ, this amendment governs.
- Issue: #3387.

1. *Old:* "Before it returns a failure, the callee releases everything it owns, including an owned `edit` argument it took over, as today's lowering releases its owned values on a failure path." *New:* the same sentence, followed by "The arguments of a call that lends one (ADR 0072, amendment for #3387) are not among them: the callee has not taken any at a point where it can still fail or be canceled, and the caller still holds them."
2. *Old:* "since an argument moves only when the caller never reads it again, including on its failure path (`spec/16 §4` rule 7)." *New:* "since an argument moves only when the caller never reads it again, including on its failure path (`spec/16 §4` rule 7), and a lent argument is taken only where no failure can follow."
3. *Added at the end:* "An abort after the callee took an argument of a call that lends one has a failure tag of its own, on which the caller stops and reads and releases nothing."

## Amendment: `F64` in direct calls (2026-12-31, #3336)

- Status: Accepted by the Owner on 2027-01-01 (decision 249). The accepted text of this record above this amendment is unchanged; where the two differ, this amendment governs.
- Rule 7, item 1: "(`int8_t` … `uint64_t`, `bool` as `uint8_t`)" reads "(`int8_t` … `uint64_t`, `bool` as `uint8_t`, and `double` for `F64`, canonical as ADR 0114 rule 6.1 requires)".
- Rule 4, the box conversion: besides the `I64` and `U64` values outside the tagged range, every boxing of an `F64` allocates, one object of 8 bytes, as the note of 2026-10-16 states.
- Rule 4, cost: a value that a direct call passes raw, and that both the caller and the callee need as a word, is boxed in each of them. That is one allocation more than passing one word, for an `F64` and for an `I64` or `U64` outside the tagged range. Results, failures, their order and traces do not change.

## Note (2026-12-25): the check points of ADR 0102's amendment (#3520)

- Status: Accepted by the Owner on 2027-01-01, decision 249.

**Rule 2.** "This is the only access to runtime memory that generated code makes, and ADR 0106's RB-2 names it as its single allowed form of indexing" reads "This and the check points of ADR 0102's amendment of 2026-12-25 are the only accesses to runtime memory that generated code makes, and ADR 0106's RB-2 names this one as its single allowed form of indexing".
