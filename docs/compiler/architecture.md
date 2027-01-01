# Compiler architecture (reference implementation, v0.1)

Status: Normative for the reference implementation.

## 1. Goals, in priority order

1. **Faithful to the spec.** The checker implements `spec/10`, the interpreter implements `spec/11`, the verifier implements `spec/12`. When in doubt, the spec wins.
2. **Deterministic.** Same inputs, same outputs, byte for byte (`spec/12 §10`).
3. **Agent-grade diagnostics.** Every error has a code, precise spans, JSON output and repairs where possible.
4. **Simple.** Readable code over clever code. Performance matters only where it keeps tier 0 interactive.

## 2. Workspace

```text
Cargo.toml                 workspace
rust-toolchain.toml        pinned stable toolchain
verification.lock          pinned solver (repository-level, used by tests)
crates/
  una-diag/               Diagnostic, codes registry, human and JSON rendering, explain texts
  una-syntax/             source files, spans, lexer, parser, AST with trivia
  una-fmt/                canonical formatter
  una-project/            una.toml, verification.lock, module discovery
  una-core/               Core IR types, printer, Core RL formulas
  una-check/              resolution, types, effects, capabilities, labels, inference, elaboration to Core
  una-verify/             obligation generation, SMT-LIB encoding, solver driver, cache, counterexamples
  una-interp/             Una Abstract Machine, host capabilities, traces, example harness
  una-report/             reserved for build report assembly; v0.1 assembles the report in una-cli (D-132)
  una-codegen/            native code generation: Core IR to an object file through Cranelift (v0.2, ADR 0055)
  una-http/               the HTTP/1.1 client of `Http`, over TCP or rustls, shared by both engines (v0.2, ADR 0074)
  una-crypto/             own cryptography for TLS: SHA-2, HMAC, HKDF, ChaCha20-Poly1305, X25519, AES-GCM, and Ed25519, ECDSA and RSA verification; pure Rust, `unsafe` forbidden (ADR 0133)
  una-hash/               keyed hashing: SipHash-2-4, the hash encoding, the process and table keys, the ordered hash table, shared by both engines (ADR 0119)
  una-rt/                 the runtime library of native executables; its ffi.rs is the only unsafe code (ADR 0058)
  una-lsp/                the language server of `una lsp`: LSP over stdio, the server's state (v0.2, ADR 0063)
  una-mcp/                the server of `una mcp`: MCP over stdio, the tool table, the checks of a call's arguments, the queue of calls (ADR 0150)
  una-itaty/              the Itaty registry service: log, tiles, name map, checks of submissions, HTTP endpoints (ADR 0122 S8)
  una-z3/                 the call into the Z3 front end built into `una`: its entry, arguments and the solver's build; the third place with `unsafe` (v0.4, ADR 0124)
  una-link/               the internal linker of `una build`: Mach-O for aarch64-apple-darwin, chained fixups, unwind information, the ad-hoc signature, the verifier (v0.4, ADR 0124 step 3); for the musl targets, the scan of the ELF inputs (step 4a) and the ELF reader and relocation engine of rule 24, tested against `ld.lld` and GNU `ld` but not yet linking (step 4b)
  una-cli/                the `una` binary (the only compiler crate that does I/O to the terminal; una-rt is the I/O of native executables)
tests/conformance/         language conformance suite (`testing.md`)
examples/                  reference programs
```

Dependency direction, as the crates' `Cargo.toml` files declare it, where `a` ← `b` means that `b` depends on `a` (no cycles): `diag` ← every other crate but `hash` and `link`, which depend on no workspace crate (ADR 0119, ADR 0124); `syntax` ← `fmt`, `core`, `check`, `verify`, `interp`, `cli`; `project` ← `check`, `cli`; `core` ← `check`, `verify`, `interp`, `cli`; `fmt`, `check`, `verify`, `interp`, `report`, `codegen` ← `cli`; `core` ← `codegen`, whose tests alone also use `check` and `project`, for the declarations of the host's operations; `diag`, `core`, `interp` ← `rt`, whose tests alone also use `codegen`, to hold the check points it emits to the runtime's own. `una-rt` is a static library that `una build` links into executables, not a dependency of `cli`; it shares the interpreter's grants and trace form. `check`, `verify` and `interp` do not depend on one another: `cli` runs them in turn and passes each one the Core IR that `check` elaborates. `report` is a stub that depends only on `diag` (D-132). (v0.2, ADR 0063.) `diag` ← `lsp` ← `cli`: `cli` passes the server a workspace that checks and formats a package, so `lsp` needs no other crate and no crate depends on `cli`. (ADR 0150.) `diag` ← `mcp` ← `cli`, in the same way: `cli` passes the server the function that runs a command. (ADR 0122.) `syntax`, `project` ← `itaty`: the registry service reuses the client's formats and verification, and no crate depends on it. (v0.4, ADR 0124.) `sys` ← `z3` ← `cli`: `una-z3` depends on `una-sys` alone, for the confinement record, and only `cli` depends on it. (v0.4, ADR 0124 step 3.) `link` ← `cli`: `una-link` depends on no workspace crate, and only `cli` depends on it.

## 3. Pipeline

```text
source files
  → una-syntax   lex (INDENT/DEDENT) → parse → AST (+ trivia for the formatter)
  → una-fmt      canonical check (U7001) ─────────────────────────────── tier 0
  → una-check    resolve modules and names
                  check kinds, types, labeled calls, exhaustiveness
                  check capabilities, effects, failures, inference for private fns
                  check information flow (labels, pc, sinks, policies)
                  elaborate to Core IR (spans preserved)             ─── tier 0
  → una-verify   generate obligations over Core → encode → Z3 → statuses ─ tier 1
  → una-interp   run main or examples over Core IR
  → una-codegen  compile main to an object (una build, v0.2) → cc links it with una-rt
  → una-cli      assemble the report from check, verify and interp results (una-report is reserved for it)
```

A declaration with tier 0 errors is not elaborated and produces no obligations. Other declarations continue, so one run reports as many independent problems as possible.

## 4. Key data structures

| Structure | Crate | Notes |
| --- | --- | --- |
| `FileId`, `Span { file, start, end }` (byte offsets) and `LineIndex` | syntax | Conversion to 1-based line and scalar-value column only at rendering time |
| `Symbol` (interned string) | syntax | Deterministic interner; never iterate the interner for output |
| AST | syntax | Typed node structs; child vectors; every node has a `Span`; comments attached as trivia |
| `DeclId`, `ExprId` | check | Index types into per-module arenas |
| `Type` | core | `Refined { base, pred: Formula, label }`, `Fn { params, ret, uses, fails, label }` |
| `Formula` | core | RL as a small AST; used by types, contracts and the verifier |
| Core IR | core | Owned tree per declaration, ANF, unique binders, spans on every node |
| `Obligation` | verify | `{ id, kind, declaration, span, hypotheses: Vec<Formula>, goal: Formula }` |
| `Diagnostic` | diag | Exactly the JSON shape of `spec/13 §1` |

## 5. Error recovery

- The lexer reports and skips invalid characters; indentation errors resynchronize at the next line.
- The parser synchronizes at the next line with zero indentation that starts a declaration keyword, `pub`, or a lower identifier followed by `(`.
- The checker isolates failures per declaration. An unresolved name gets an error type that suppresses cascading errors.
- (#581.) An unresolved name reports one diagnostic, at the reference. Its error type carries its origin, `Unknown`: only a reference to a name that does not resolve makes it, and only a declaration that such a type reaches stops reporting what inference left unsolved there. That covers an inference variable, a lambda's parameter, and an ordering on an unsolved type. Every other error type, the type of a call of a `Never` value for one, absorbs nothing more. So the absorption only ever applies in a package that U1001 or a syntax error already rejects, and no source that is rejected is accepted because of it.
- (ADR 0096.) A file with a syntax error is resolved and typed without its broken declarations, those that hold a syntax error. The names they would have declared are poisoned: a reference to one is unknown, with the error type, never U1001. When no name of a broken declaration can be read, every unresolved name of its module is unknown. A declaration that reaches a poisoned name is a dependent: its effect, flow and canonical-form diagnostics are withheld, and so is a U1001 or U1006 at a poisoned name, which type checking reports for a variant or a method-syntax call (ADR 0096 rule 9, with the note of 2026-10-13). Only a broken module header leaves the whole module out, as before.
- (ADR 0096 rule 12, #1573.) The recovery pass is O(n log n), not linear: each lookup of the declaration that holds a byte offset (`BrokenFile::in_broken`, the declaration of each syntax error) and of the line that holds an offset (the U0101 and U0001 repairs of `una_syntax::rewrite`) is a binary search over starts that increase strictly, O(log d) or O(log L). The U0001 renames of names that start with `_` read the file's words once into a set, O(n log w), and look each candidate name up in O(log w). Before #1573 these lookups were scans, O(errors x declarations) and O(errors x file size). The scaling tests `checking_past_broken_declarations_takes_linear_cpu_time` and `renaming_underscored_names_takes_linear_cpu_time` (`crates/una-cli/tests/recovery.rs`) bound a doubling at 2.5 times; both, and `renaming_underscored_names_in_one_declaration_takes_linear_cpu_time` beside them, read the processor time of a child of the test binary (#2111, #2166). The renames of `_` names still rescan the declaration that holds each error, so one very large declaration with thousands of such names stays quadratic in its own size (follow-up card). The wording of rule 12 is the subject of `docs/plan/0096-rule-12-amendment-draft.md`.

## 6. Determinism rules

- No `HashMap` or `HashSet` in anything that affects output order; use `BTreeMap`, `BTreeSet` or `IndexMap`.
- Parallelism (solver calls, per-module checks) collects results and sorts them before reporting.
- No timestamps, random numbers, absolute paths or environment-dependent values in diagnostics, reports or snapshots. Paths are relative to the package root.

## 7. Dependencies

Allowed without an ADR: `clap`, `serde`, `serde_json`, `toml`, `ariadne` (human diagnostics rendering), `indexmap`, `sha2`, `rayon`, `insta` and `pretty_assertions` (dev only). Anything else needs an ADR stating why the standard library or an allowed crate is insufficient. `Int` and every exact integer step use Una's own big integer, `una_core::bigint` (#1093), not a crate.

`una-interp` enables the feature `compress` of `sha2` (#2120), in its own manifest: it makes the SHA-256 compression function a public name and adds no code and no dependency (`Cargo.lock` does not change), and since Cargo compiles one `sha2` for a build, every crate built with `una-interp` sees that name. The HMAC of `Keys.hmac`, `una_interp::hmac_sha256`, calls it with a hash state of its own, and the padding and length encoding of SHA-256 are that routine's own code (`docs/security/tcb.md` §3.4), so that the routine can overwrite the state with the padded key before it returns. `una-interp` and `una-rt` still do not depend on `una-crypto` or `zeroize`: the wipe is `fill(0)` and `std::hint::black_box`, as in `una_project::registry::keyfile::wipe`, a wipe without a volatile write, which ADR 0133 rule 7 calls removable by an optimizer. It rests on a measurement on the pinned toolchain, not on a guarantee.

Allowed by ADR 0055, for the native backend crates `una-codegen` and `una-rt` only (v0.2): `cranelift-codegen`, `cranelift-frontend`, `cranelift-module`, `cranelift-object` and `target-lexicon`.

Allowed by ADR 0074, for `una-http` only (v0.2): `rustls` with its `ring` provider, and `webpki-roots`, the TLS stack of the `Http` capability, with their dependencies (`rustls-webpki`, `rustls-pki-types`, `untrusted`, `subtle`, `zeroize`, `once_cell`, `getrandom`). They are in the trusted base. Executables that never use `Http` do not link them.

Allowed by ADR 0116 (Appendix A, amendment of 2026-10-19), for `una-sys` only: `libc`, the Rust declarations of the operating system's interface (`sigaction`, `pipe`, `fcntl`, `write`, `read`, `raise`). It is bindings only: no C source is built, and it adds nothing to the supply chain, since it is already a dependency of crates in the lockfile (`getrandom`, `cpufeatures`, `ring`, `rustix`).

Allowed by ADR 0119, for `una-hash` only: `getrandom`, the process key of keyed hashing from the operating system's cryptographic random source. Its own `unsafe` code puts it in the trusted base (`docs/security/tcb.md`).

Allowed by ADR 0133 (accepted on 2026-11-02), for `una-http`: `una-crypto`, `getrandom` (already allowed above for `una-http` by ADR 0074 and for `una-hash` by ADR 0119) and `zeroize`, as optional dependencies of the features `own-crypto` and `own-provider`, the own TLS provider (`rustls` on `una-crypto`). `rustls` no longer has the `ring` feature in the workspace; `una-http`'s default feature `ring` enables it until the switch of ADR 0133 rule 17. As dev-dependencies of `una-http` only: `ring` (the reference providers' signer and the differential tests), `rustls` with its `ring` feature (the test servers) and `serde_json`. Without the `ring` feature `cargo tree -p una-http -e normal,build` has neither `ring` nor `cc`.

Allowed by ADR 0133 (accepted on 2026-11-02), for `una-crypto` only: `zeroize`, the volatile wipe of secrets, already in the lockfile through `rustls`; pure Rust. As dev-dependencies of `una-crypto` only: `ring` and `curve25519-dalek` (the references of the differential tests), `serde_json` and `sha2`. No build script, no `-sys` crate, no foreign code.

`una-lsp` (ADR 0063) adds no dependency: its JSON-RPC transport and its LSP types are written on `serde_json`. The transport does not trust its peer with memory (#1476): a header line holds at most 4 KiB (`MAX_HEADER_LINE`, its line ending not counted), a frame at most 16 header lines (`MAX_HEADER_LINES`) and a body at most 64 MiB (`MAX_CONTENT_LENGTH`, room for a document of several MiB however JSON escapes it). Input past a bound is refused with an `InvalidData` error before anything of its size is buffered or reserved.

The JSON text of a body has two more bounds (#2100), since the values a parser makes take far more memory than the bytes they are read from: `[{"":0},{"":0},...]` makes about 100 bytes of values for each byte of text, so a 64 MiB body made more than 6 GiB. The transport passes once over the bytes of a body, in O(n) time and O(1) space, before `serde_json` makes any value, and refuses a body nested deeper than 127 arrays and objects (`MAX_DEPTH`, the bound `serde_json` already has) or with more than 131,072 values (`MAX_VALUES`). A value is the body's own value, an element of an array or a member of an object, its key included. The count is exact for JSON, and for other text it is never under what the parser makes before it stops. The arithmetic, for 64-bit targets: a `serde_json::Value` is 32 bytes; the costliest shape is an object with one member, whose map allocates a B-tree leaf with room for 11 keys of 24 bytes and 11 values of 32 bytes, 632 bytes, and whose own slot in the array around it is held up to three times over while the array grows (96 bytes), so 728 bytes for 2 values, 364 a value; the largest cost measured is 373 bytes a value (an object whose members are one-member objects); the bound counts 512 bytes a value, and 131,072 × 512 bytes = 64 MiB. The memory of one frame is then at most:

| What | While the frame is parsed | Once parsed |
|---|---|---|
| The body | 64 MiB | freed |
| The text of its strings | 192 MiB: a string with escapes grows in the parser's buffer, which doubles, and is then copied (3.0 times a 64 MiB string was measured; a string without escapes is 1.0 times) | 64 MiB |
| Its values | 64 MiB | 64 MiB |
| Total | 320 MiB, 5 times `MAX_CONTENT_LENGTH` | 128 MiB, 2 times |

The strings and the values share the 64 MiB of the body, so no frame reaches both of their rows at once. A document sent in `didOpen` or `didChange` is one long string: it costs its own size once parsed. The numbers were measured with `serde_json` 1.0.151 and its default features; a test fails if a `Value` grows past 32 bytes.

A refused frame is never silent (#2100). Every refusal is a diagnostic, U7016 (#2156, `spec/13 §5`), at the empty `file` at 1:1. It goes to stderr, one line each: `error[U7016]: <message>`, or with `--json` one `una.diagnostic/1` document whose `limit` key holds the name of the bound passed, its value and the value seen (`spec/13 §1`). The server sends the same code and text to the editor as a `window/showMessage` notification of type error, which is valid in any state of the protocol and needs no request id (the id of a refused frame is not known, since the frame was not parsed). The value seen is the first count past the bound for a header line, the header lines, the values and the depth, since the transport reads no further, and the length stated for a `Content-Length` (`null` when it does not fit in 64 bits). What follows depends on whether the input is still framed:

| Refused | The input | What the server does |
|---|---|---|
| A body past `MAX_DEPTH` or `MAX_VALUES` | Still framed: the body was read whole | Drops the frame and goes on with the next one. A request in a dropped frame gets no response. The session exits with code 1 when it ends |
| A header line past `MAX_HEADER_LINE`, a header past `MAX_HEADER_LINES`, a header line that is not UTF-8, a `Content-Length` that is missing, not a number or past `MAX_CONTENT_LENGTH` | Not framed: the body was not read, so where the next frame starts is not known | Cancels the checks in flight, reads no further and exits with code 1 |
| A body that is not JSON | Read whole, but the peer does not speak the protocol, and a wrong `Content-Length` is the usual cause | The same: exit code 1 |
| A header or a body cut short by the end of the input: after a header line, inside one, or inside the body | Ended | The same: exit code 1 |

An error reading the input is no refusal of the editor's bytes: it is one line of text on stderr and in the notification, without a code, and the command exits with code 2, as for a failure to write the output, the notification of a refusal included. A `Content-Length` value that a refusal quotes is cut at 64 characters and its control and format characters are written as `\u{...}` (`una_diag::text::quoted`, the rule `una-project` applies to what a registry serves), so the editor's bytes cannot forge the line on a terminal or reorder the text in the editor. Exit code 1 follows ADR 0036: every diagnostic with a code exits with 1.

The server never looks for the next header in bytes it refused, so it cannot read a body as headers. The end of the input between two frames is still the normal end of a session, with exit code 0 and no report.

`una-mcp` (ADR 0150) adds no dependency either: it is written on `serde_json` and `una-diag`, and a test reads its dependency tree. The pass that counts depth and values is the one of `una-lsp`, in `una-diag` (`json_bounds`). A message is one line of at most 1 MiB (`MAX_MESSAGE`), refused once it passes the bound and before more is buffered; `MAX_VALUES` is 1 MiB / 512 bytes = 2,048 and `MAX_DEPTH` is 127. By the table above, a message costs at most 5 MiB while it is parsed. Refusals are U7018, on stderr only: a message past `MAX_DEPTH` or `MAX_VALUES` is dropped, and a line past `MAX_MESSAGE`, that is not JSON or that is cut short ends the session.

The session is one loop fed by two threads: one reads the input, one runs the current call. So `ping` and a cancellation are handled while a call runs. One message at most waits between the reader and the loop, and at most 16 calls wait for their turn. A call runs through the code of the command line (`run_command` in `una-cli`), under the same guard against panics, with its output captured; the server keeps no package and no cache between calls. What it adds is the call's context (`Served`, `crates/una-cli/src/mcp.rs`): the confinement that `una-project` checks on every load (`Confinement`), one canonicalization for each link in `src/` beyond the CLI's walk, the flag that cancels it, and the check of every file before the first is written. The flag ends the solvers, and the loader, the checker (`check_types_while`), the generation of obligations (`obligations_while`), the formatter's loop and the rounds of `una fix` ask it through a hook before each unit of work; a stopped phase gives an error and no result. The longest stretch without a question is the work on one module or on one package of the lock, or one pass over the whole package, such as the resolution of its names. No proof result depends on it. The checks are the server's own, not the operating system's: a process that can already write inside the root can swap a link between the check of a path and its read; a write is checked again as it is made, against the root and against the package directory, both resolved before the load (`safe_write::write_inside`). The check is made on the temporary file once it is open; the rename that follows goes by path, as in the command line.

Allowed by ADR 0124 rule 22, for `una-link` only: `object`, already in `Cargo.lock` through `cranelift-object`, with its features `std`, `read_core`, `archive`, `macho` and `elf` (readers only), for the inputs of the link; the writer is `una-link`'s own. `una-link` also uses `sha2`, for the signature's hashes and the UUID.

Allowed by ADR 0124, for `una-z3` only: a build script, which links the Z3 front-end library that `scripts/build-z3.sh` built from the pinned source (named by `UNA_Z3_LIB` in a development build, by `UNA_EMBED_Z3` with its digest in a release build), checks the digest with `sha2` and records the pin; it runs no program, downloads nothing and compiles nothing. The library is C++ built outside Cargo, the one foreign-code exception of #1097.

## 8. Targets

- Tier 0 on a 5,000-line package: under one second on a laptop (goal, not gate).
- Interpreter: correctness only in v0.1; no performance target.
