# 0150. `una mcp`: the Agent ABI as tools of the Model Context Protocol

- Status: Accepted (2026-12-21) by the Owner, decision 174
- Decisions 173 and 174: option (a) for each of the six questions (Q1 to Q5, decision 173; Q6, decision 174), recorded under "Questions for the Owner".
- Date: 2026-12-21
- Deciders: the Owner (decisions 173 and 174). Built only when slots allow, never ahead of the R0.6 performance cards (decision 90, Q1).
- Resolves: #3416 (Owner request of 2026-12-21, agent adoption).
- Related: ADR 0063 (the language server: one binary, a hand-written JSON-RPC layer, "never runs programs"), ADR 0076 (Agent ABI versioning), ADR 0084 (`una fix`), ADR 0121 rule 2 (b) (toolchain growth), ADR 0124 (the confined solver child), ADR 0143 (the Windows target).
- Specification: changes with the implementation cards, not with this record: `spec/13 §5` (the command and its tools), `docs/guide/una-for-agents.md §19` and `§20`, `docs/compiler/architecture.md §2` and `§7`.
- Target: no edition. `una mcp` is a command of the toolchain; no program of any edition changes.
- Protocol: checked on 2026-12-21 against the MCP specification, revision `2026-07-28` (modelcontextprotocol.io/specification/latest: tools, transports/stdio, lifecycle, cancellation, roots). The draft's first text assumed the `initialize` handshake of earlier revisions; rules 1.2, 1.4 to 1.6 and 4.3 were corrected.
- Basis: `main` at `25022756f678`, read with `git show`. Paths are relative to the repository root; line numbers are those of that commit. Nothing was built, run or measured for this record. The schema names are written as the code writes them, `una.diagnostics/1` (`crates/una-diag/src/json.rs:8`), not `una.diagnostics-1` as the card has it.

## Context

### The problem

An agent drives Una through the CLI and reads its JSON: `una fmt`, `una fix`, `una --json check`, `una explain` (`docs/guide/una-for-agents.md:67-75`). With `--json`, stdout holds exactly one document and stderr stays empty (`:99`; `spec/13:306`). This works, and it needs two things the agent host must grant: a shell, and the right to run `una` with any arguments in it. A host that gives an agent a shell gives it every program on the machine, so the authority the agent holds to check a package is far wider than checking needs.

The Model Context Protocol (MCP) is the protocol through which agent hosts (Claude Code, Cursor and others) call tools of a local server: the host starts the server, lists its tools with their input schemas, and calls them with JSON arguments over JSON-RPC 2.0. An `una mcp` server would let a host grant "check, fix and format this one project" without a shell. That narrowing of authority, more than convenience, is the case for this record. The convenience is small: the CLI's `--json` output is already the structured result.

### What exists

- **The Agent ABI.** Every command but `una lsp` prints one document with `--json`, its `schema` first (`spec/13:351`; guide `:1330-1346`). The four this record uses:
  - `una.diagnostics/1` of `una check` and `una fmt` (`crates/una-diag/src/json.rs:8`; `una fmt` writes the files and then reports, `crates/una-cli/src/lib.rs:2063-2148`);
  - `una.fix/1` of `una fix` (`crates/una-cli/src/fix.rs:33`; shape at `spec/13:337-342`);
  - `una.explain/1` (`lib.rs:2285`; `spec/13:351`);
  - `una.version/1` (`lib.rs:1805`).
- **Versioning.** ADR 0076: an added key keeps the version, a removed, renamed or retyped key or a changed meaning bumps it, closed value sets bump on a new value, and the diagnostic `code` and obligation `kind` are open (`docs/adr/0076-agent-abi-versioning.md:39-53`; `spec/13:3`).
- **The language server** (ADR 0063) is the precedent for a second protocol over the same checks:
  - one binary, `una lsp`, so the CLI and the editor never drift (`0063:30-35`, `:79`);
  - JSON-RPC written by hand on `serde_json`, no dependency added (`0063:36-39`, `:80`; `docs/compiler/architecture.md:110`);
  - "It never runs programs, examples or `una build`, and it grants no capability" (`0063:65`);
  - "The Agent ABI is the model ... No check exists only in the editor" (`0063:64`);
  - a newer change cancels a running check and kills its solver processes (`0063:56`);
  - the transport bounds its peer's memory: header lines, frame size, and a single O(n) pass that refuses JSON nested past 127 levels or holding more than 131,072 values, before `serde_json` builds anything (`architecture.md:110-121`; `crates/una-lsp/src/transport.rs:19-58`); a refused frame is U7016 (`spec/13:279`, `:308`).
  - The VS Code extension starts `una lsp` over stdio (`vscode-una/src/extension.js:1`, `:121`).
- **No connection.** `una check`, `una fmt`, `una fix` and `una lsp` never open a connection or read a registry (`spec/30:299`).
- **Writes are confined to the package.** `una fmt` and `una fix` write through `write_through_rename` (`lib.rs:2131`, `:2174-2176`), which writes through a symbolic link only when the file and its directory resolve inside the root, and refuses otherwise (`crates/una-diag/src/safe_write.rs:11-13`, `:39-46`). `una fix` never applies a repair that widens authority or visibility, and never edits a manifest or a lock (`spec/13:326-327`).
- **Reads are not confined to a directory.** Three reads reach outside the package today, by design:
  - links inside the root package's `src/` are followed, and "what it names decides" (`crates/una-project/src/package.rs:367`, `:419-426`); only dependencies refuse links (`:282`, `:300-310`);
  - the manifest search walks the directories above a file (`crates/una-cli/src/package.rs:431-454`);
  - the proof cache's HMAC key lives in `UNA_PROOF_KEY` or `$HOME/.una/proof-cache.key`, made on first use (`spec/12:199-200`; `crates/una-cli/src/proof_key.rs:2`), and registry packages of a lock are read from the vendor directory or the local store (`spec/30:292-296`).
- **The solver.** Each query runs in a confined child with a wall-clock limit (default 60 s) and a memory limit (default 4096 MiB, range 256 to 1,048,576) (`crates/una-cli/src/args.rs:73-78`; ADR 0124 rules 6 and 7). `unknown` is an error and is never cached on `wallclock` (`spec/12:197`). On macOS a sandboxed process cannot apply a second sandbox profile, so a solver child inside an outer sandbox checks that the outer profile denies network access and writes outside the temporary directory, or fails with U5003 (`docs/adr/0124-one-binary.md:101-105`, `:232-233`).
- **Supply chain.** `deny.toml` admits only crates.io, denies yanked versions and fails on advisories (`deny.toml:14`, `:57-59`); `supply-chain/crates.tsv` lists exactly the crates.io packages of `Cargo.lock`, checked by `crates/una-cli/tests/dependencies.rs` (`scripts/deps-audit.sh:1-19`). There is no `cargo vet` configuration. Crates beyond the allowlist need an ADR (`architecture.md:94`). `Cargo.lock` has no async runtime (no `tokio`).
- **Toolchain growth.** Trust the toolchain adds for everyone needs its record, a security review before merge, and a listing in the record's Security part (`docs/adr/0121-the-terms-of-a-preview-edition.md:171-175`).
- **Lane S** covers named crates and paths (`ops/coordination/OPERATING.md:21`; the path list `ops/coordination/LANE-S-SPEC-2026-12-17.md:86`); neither `crates/una-lsp/` nor `crates/una-cli/src/lsp.rs` is on it.
- **No record mentions MCP.** `git grep -i mcp` on `main` finds only `/.mcp.json` in `.gitignore:21`. ADR 0063 rejected a daemon shared by the CLI and the editor (`0063:86`).

## Decision

In one paragraph: `una mcp [root]` serves five tools over stdio, `check`, `fix`, `fmt`, `explain` and `version`, whose results are the documents the CLI prints with `--json`, byte for byte. It is confined to one project root fixed when it starts: every path argument is relative and must resolve inside the root, links that lead out are refused, it opens no connection, writes only through `fix` and `fmt` when a call sets `write: true`, and never runs a program. The JSON-RPC layer is written in Rust on `serde_json`, as the language server's is, with no new crate. The protocol revision is pinned per release. The work is lane S.

### 1. Surface

1. **The command.** `una mcp [root]` speaks MCP on stdin and stdout, in the stdio transport: newline-delimited JSON-RPC 2.0 messages, UTF-8, none holding a newline. stdout carries only protocol messages; diagnostics of the server itself go to stderr, as for `una lsp` (`spec/13:306`, `:308`). `root` defaults to the current directory. A library crate, `una-mcp`, holds the transport, the protocol types, the tool table and the argument checks; `una-cli` passes it the functions that run the commands, as `lsp.rs` does for `una-lsp` (`0063:30-34`). Reason: one binary and one version, as ADR 0063 L1 decided, and no crate depends on `una-cli`.
2. **The methods.** `ping`, `tools/list`, `tools/call` and `notifications/cancelled` (with `requestId`), under the revision of rule 4.3. In MCP revision `2026-07-28` there is no `initialize` handshake: each request names its revision in `_meta`, and a request naming a revision the server does not implement gets `UnsupportedProtocolVersionError` (-32022) with the list it supports. For the legacy revision of rule 4.3, `initialize` and `notifications/initialized` are answered, for it only. Every other method is answered with JSON-RPC error -32601. The server declares only the `tools` capability, with `listChanged: false`, and never sends a request to the client: no sampling, no elicitation, no `roots/list` (roots are deprecated in `2026-07-28` and "are informational guidance rather than an access-control mechanism"; the root of rule 2.1 is the server's own). Reason: a server that asks the host's model for text, or asks the user for input, has authority over the session that checking does not need.
3. **The tools.** Each tool runs the CLI command shown, in process, with `--json`, the working directory being the root. `path` is a relative path, default `"."`.

   | Tool | Input | Same as | Result `structuredContent` |
   |---|---|---|---|
   | `check` | `path`; `tier`: 0 or 1, default 1 | `una --json check <path> --tier <tier>` | `una.diagnostics/1` |
   | `fix` | `path`; `tier`: 0 or 1, default 1; `write`: boolean, default `false` | `una --json fix <path> --tier <tier>`, with `--dry-run` unless `write` is `true` | `una.fix/1` |
   | `fmt` | `path`; `write`: boolean, default `false` | `una --json fmt --check <path>` unless `write` is `true`, then `una --json fmt <path>` | `una.diagnostics/1` |
   | `explain` | `code`: a string | `una --json explain <code>` | `una.explain/1` |
   | `version` | none | `una --json --version` | `una.version/1` |

   Every input object has `additionalProperties: false`. No tool takes a solver limit, a grant, an output file or any other flag. The `--timings` file of `una check` (`spec/13:347`) is not offered, since it writes a file the caller names.
4. **The result.** For exit codes 0 and 1, the result holds the document as `structuredContent` and the same JSON text as one `text` content item, for hosts that read only text. `isError` is `true` exactly when the command would exit with 1, so an unproven obligation, `unknown` included, can never read as a success. Exit code 2, a usage error of the command (such as a path that names no package), and every refusal of rule 2, is a result with `isError: true`, whose `structuredContent` is a refusal document `una.mcp-refusal/1` (`schema`, the usage-error message `una` writes to stderr, and for a refusal of rule 2 its kind), and the same text as one `text` item. MCP requires a tool that declares an `outputSchema` to return conforming structured results and states no exception for error results, so no result of this server omits `structuredContent`. Exit code 3, an internal compiler error (U8001), is a result with `isError: true` and the U8001 document; the server then exits with code 3 once the response is written, since the state of a process after a panic is not trusted.
5. **Output schemas.** Each tool declares an `outputSchema` that requires the key `schema` with one of two constant values, its document's (such as `"una.diagnostics/1"`) or `"una.mcp-refusal/1"`, and allows any other key. The full shape stays defined by `spec/13`, as for the CLI. Reason: `main` has no JSON Schema of any `una.*` document, and writing five that must track `spec/13` is a second definition of the ABI. A later record may add them.
6. **One new document.** The results are the existing documents, and refusals are `una.mcp-refusal/1` (rule 1.4), defined in `spec/13 §5` with the others. The other new name is the revision of the tool table, `una-mcp/1` (rule 4.2).
7. **Tools only.** No MCP resources and no prompts in this record. The explain texts are reachable through `explain`. "Una, compact" (`docs/guide/una-compact.md`) is not built into `una` today, and serving it would add a second copy of a guide that `crates/una-cli/tests/guide.rs` checks in the repository. Question Q3 asks whether to add it as a resource.
8. **Not in this record.** `obligations`, `contract`, `report`, `trace` and `core` are read-only and could be tools later, by amendment. `run`, `test` and `build` are never tools (rule 2.5).
9. **Annotations.** `check`, `explain` and `version` carry `readOnlyHint: true`; `fix` and `fmt` carry `readOnlyHint: false`, `destructiveHint: false` and `idempotentHint: true`. These are hints to the host, which MCP does not bind it to honor; the server's own checks of rule 2 are the guarantee. `check` writes the proof cache in `.una/cache/proofs/` as `una check` does (`spec/12:197`), which is cache, not source.

### 2. Authority

1. **The root.** The root is fixed when the server starts, made canonical once, and never changes for the session. It must be a directory. The server refuses to start (exit code 2) on a root that is the file-system root or the user's home directory itself, since a session confined to either is confined to nothing. Roots the client announces are ignored. Reason: authority comes from the person who starts the server, not from a message of the peer.
2. **Path arguments.** A `path` is checked before any file is read:
   - it is a relative path; an absolute path, a Windows drive or UNC prefix, an empty component or a `..` component is refused, checked on the text, before the file system is asked;
   - the root joined with it is made canonical, which resolves every link on the way, and the result must be the root or below it;
   - a path that does not exist is refused.

   A refused argument is JSON-RPC error -32602 with a message naming the rule, and nothing runs. The text of the path is quoted in the message with control and format characters escaped, as `una_diag::text::quoted` does for an editor's bytes (`architecture.md:132`).
3. **Reads under the root.** The server loads packages with two refusals the CLI does not have, so that a result is never computed from a file outside the root:
   - a link inside the package's `src/`, or the manifest, that resolves outside the root is refused, where the CLI follows it (`crates/una-project/src/package.rs:419-426`);
   - a path whose manifest search (`crates/una-cli/src/package.rs:431-454`) would find its manifest above the root is refused, where the CLI would check it as a file of that package.

   Each refusal is a usage error (rule 1.4). So every result the server returns equals the CLI's output for the same arguments in the root, or the call is refused: the server never gives a result the CLI would not.
4. **What the server reads and writes outside the root.** Only what the same commands already read or write: the proof-cache key (`spec/12:199`), the registry packages of the lock in the local store (`spec/30:292-296`), and its own executable, re-run as the solver child (ADR 0124 rule 3). It reads no environment variable that the CLI's commands do not.
5. **No programs.** No tool runs `main`, a test, an example, `una build`, or any other program. The only processes the server starts are its solver children (ADR 0124). This is ADR 0063 rule 9 (`0063:65`) for a second protocol. Reason: a program's capabilities come from grants (`spec/13:312`), and a tool call is a message of a peer the server does not trust; granting from it would be ambient authority. A later record that wants `test` must bound it by grants the person fixes at start, never per call.
6. **No network.** The server opens no listening socket and no connection; the commands it runs open none (`spec/30:299`).
7. **Writes.** Files change only in a call of `fix` or `fmt` whose `write` is `true`, through `write_through_rename` with the root as its root (`lib.rs:2174-2176`), and only modules of a package, never a manifest or a lock (`spec/13:327`). `fix` keeps its own refusal of repairs that widen authority (`spec/13:326`); no argument changes it.
8. **No OS sandbox of the server in this record.** The server is confined by its own checks, not by the operating system. On macOS, a server sandboxed with write access to the root would put its solver children inside an outer sandbox whose minimum ADR 0124 sets (`0124:101-105`); whether a profile can give the server its writes and still meet that minimum is not established. A later record may confine the server itself.

### 3. The protocol layer and "no foreign code"

1. **Written in Rust in the toolchain.** `una-mcp` writes the JSON-RPC 2.0 messages and the subset of MCP that rule 1.2 needs on `serde_json`, as `una-lsp` does (`0063:36-39`). It depends on `una-diag` and `serde_json` only. No crate enters `Cargo.lock`; `supply-chain/crates.tsv`, `deny.toml` and the deps gate are unchanged. A test fails if `cargo tree -p una-mcp -e normal` lists anything beyond workspace crates and `serde_json` with its own dependencies.
2. **Not foreign code.** MCP is a wire protocol, not code; the server is Rust in the toolchain. Rule 17 of ADR 0121 and the invariant hold as written.
3. **The bounds pass is shared, not copied.** The single pass that refuses JSON past `MAX_DEPTH` or `MAX_VALUES` before parsing (`architecture.md:112`) moves from `crates/una-lsp/src/transport.rs` into a crate both servers use (`una-diag`), unchanged in behavior for `una lsp`.
4. **Message bounds.** A message (one line) holds at most 1 MiB (`MAX_MESSAGE`); `MAX_VALUES` scales with it, 1 MiB / 512 bytes = 2,048 values, by the same arithmetic as `architecture.md:112`; `MAX_DEPTH` stays 127. Every tool's input is a few short strings, so 1 MiB is far above need. A line past the bound is refused once the bound is passed, before more is buffered. Refusals are reported as `una lsp` reports them, with a new code (rule 5.3): a bound passed inside a well-formed line drops the message; a line that is not JSON, or input cut short, ends the session with exit code 1.

### 4. Versioning

1. **Results follow the documents.** A tool's result is the document of its command, so its version is the document's, under ADR 0076. When `una.fix/1` becomes `una.fix/2`, `fix` returns `una.fix/2` from that release on, and its `outputSchema` names it. Tool names carry no version.
2. **The tool table is a versioned schema.** The set of tools, their names and their input schemas are the schema `una-mcp/1`, defined in `spec/13 §5`. ADR 0076's rules apply to it: adding a tool or an optional input key keeps the version; removing or renaming a tool or a key, making a key required, changing its type, or changing what a tool or key means bumps it. The table is fixed per release (`listChanged: false`).
3. **The protocol revision is pinned.** Each release of `una` implements a fixed list of MCP revisions, named in `spec/13 §5`: `2026-07-28`, the current revision when this record was checked (2026-12-21), and the last legacy revision `2025-11-25` (Question 6, decision 174), whose `initialize` handshake hosts may still use. A request naming any other revision gets -32022 with that list. A change of revision is a toolchain change with a changelog fragment, not an ABI bump.
4. **Discoverable.** `una.version/1` gains the key `mcp`, `{"protocol": "<revision>", "tools": "una-mcp/1"}`, after `z3`. It is an added key, so the schema stays `una.version/1` (ADR 0076 rule 1). The server's `serverInfo.version` is the `una` version.

### 5. Security

1. **Lane S.** `una mcp` is a new entry point that takes input from a peer the server does not trust and can write files. Every card of this record is lane S, and `crates/una-mcp/` and `crates/una-cli/src/mcp.rs` join the lane S path list (card 5). Under ADR 0121 rule 2 (b) this is toolchain growth: this record, a security review before each merge, and this part.
2. **Threats and answers.**

   | Threat | Answer |
   |---|---|
   | Prompt-injected tool arguments: a model steered by text it read calls `fix` or `fmt` with `write: true`, or on a path it should not touch | Writes reach only modules of packages inside the root (rules 2.2, 2.3, 2.7); `fix` never applies a widening repair (`spec/13:326`); the default is no write. The host's approval of a call is the host's; the server does not rely on it |
   | Path traversal: `..`, absolute paths, drive or UNC prefixes, links | Rule 2.2 on the text, then on the canonical path; rule 2.3 for links inside a package; the writer's own check (`safe_write.rs:39-46`) stays as a second line |
   | A link swapped between the check and the read (a race) | Not fully closed by rule 2: a process that can write inside the root can race the check. Writes are still re-checked at the write (`safe_write.rs`); reads may read a file outside the root during the race. This is recorded, not hidden; an OS sandbox (rule 2.8) would close it |
   | Resource exhaustion: huge or deep messages | Rule 3.4 bounds a message to 1 MiB and its parse to 5 times that, as `architecture.md:119` computes for the LSP |
   | Resource exhaustion: costly calls | The solver's wall-clock and memory limits per query are those of the CLI's defaults, or values given on the command line of `una mcp` within the CLI's ranges (`args.rs:73-78`), never by a call. One call runs at a time; at most 16 requests wait, more are refused with JSON-RPC error -32000. A call has a wall-clock limit, default 600 s, set only at start; past it the call is cancelled. `notifications/cancelled` cancels the running call and kills its solver children (`0063:56`). A cancelled call returns a JSON-RPC error and never a partial document |
   | Solver `unknown` read as success | `unknown` stays U5002, exit code 1, `isError: true` (rule 1.4); the server never retries a query and never changes the lock's budget |
   | Text from the project reaching the model: diagnostics quote identifiers and strings of the code, which may carry instructions aimed at the agent | Not something a server can remove: the result is data. The server adds nothing of the project to tool names, descriptions or the `instructions` of `initialize`, which are fixed strings of the release. Hosts are responsible for treating tool results as data |
   | Writes to stdout by anything but the protocol, which would corrupt the session | stdout is written only by the transport; command output is captured in a buffer, as `--json` holds it (`lib.rs:1025-1029`) |
3. **A new diagnostic code.** The next free code of the project domain, U7017 (`spec/13:279` ends at U7016), "a message of the client that `una mcp` refuses", with the shape of U7016 and its `limit` key. U7016 is not reused, since its meaning names `una lsp` and changing a code's meaning is a change ADR 0076 rule 2 does not allow without a bump.
4. **Nothing new in the report.** No `checked`, `trusted`, declassification, `tcb` or `out_of_model` entry. No proof result can differ from the CLI's, since the server calls the same functions with the same lock and limits.

### 6. Complexity

Let C(cmd, P) be the time and space of the CLI command `cmd` on package P, as it is today; m the bytes of a message (at most 1 MiB); d the number of components of `path`; r the bytes of the result document.

| Tool | Time | Space |
|---|---|---|
| Any message | O(m) for the bounds pass and the parse | O(m), at most 5 MiB while parsing (rule 3.4) |
| Path check | O(d) on the text, plus one canonicalization, O(d) system calls | O(length of the path) |
| `check` | C(`check --tier t`, P) + O(r) to write the result | C(`check`, P) + O(r): the document is held whole, as `--json` holds it |
| `fix` | C(`fix`, P), at most 16 rounds (`spec/13:333`), + O(r) | C(`fix`, P) + O(r) |
| `fmt` | C(`fmt`, P), or C(`fmt --check`, P), + O(r) | C(`fmt`, P) + O(r) |
| `explain` | O(1): a table lookup (`lib.rs:2281-2290`) + O(r) | O(r) |
| `version` | O(1) | O(1) |
| Between calls | none | O(1) beyond the binary: the server keeps no package, buffer or cache in memory between calls. The waiting queue holds at most 16 messages, 16 MiB; with one call at a time, this is the rate limit MCP requires of a server ("Rate limit tool invocations") |

The rule-2.3 refusals add O(number of links in `src/`) canonicalizations to the walk the loader already makes.

### 7. Edition and specification

1. **No edition change.** No program of any edition is read differently. Nothing enters ADR 0121's ledger but the Security part above.
2. **`spec/13 §5`** gains a row `una mcp [root]` and a paragraph: the tool table `una-mcp/1` (rule 1.3), the result rule (1.4), the confinement (2.1 to 2.7), the bounds and U7017 (3.4, 5.3), and the pinned revision (4.3). The row for U7017 joins `spec/13 §4`. The `una.version/1` key `mcp` joins its description.
3. **The guide.** `docs/guide/una-for-agents.md §19` gains one bullet for `una mcp` beside `una lsp`, and `§20` one sentence that the tools return the same documents. The text lands only with the implementation, so planned work is never shown as shipped.
4. **Architecture.** `docs/compiler/architecture.md §2` lists `una-mcp`; `§7` states that it adds no dependency and gives its bounds.

## Soundness argument

The server adds no check and no proof. Every result is the output of a CLI command run on the same files, with the same lock and solver limits, or a refusal (rule 2.3), so a result the server reports as a success is one `una --json check` reports as a success on the same tree. The confinement rules only remove behavior (they refuse calls); none adds a read, a write or a grant the CLI lacks.

## Consequences

- **Easier.** A host can give an agent check, fix and format for one project without a shell. Agents get typed tool definitions and discover the ABI from `tools/list`.
- **Harder.** One more entry point to review and keep, a second JSON-RPC transport beside the LSP's, and a protocol revision to track. MCP revisions have changed every few months; each change of the pinned revision is work.
- **Behavior that differs from the CLI, on purpose.** The server refuses links that lead out of the root and manifests above it (rule 2.3), where the CLI follows or finds them.
- **Deferred.** Full JSON Schemas of the `una.*` documents; resources and prompts; read-only tools beyond the five; an HTTP transport; an OS sandbox of the server.

## Alternatives considered

| Option | Cost | Verdict |
|---|---|---|
| **A. `una mcp` over stdio, hand-written** (this record) | One crate of about the size of `una-lsp`'s transport and protocol, no dependency, lane S review | Chosen |
| **B. No server:** agents keep the CLI and `--json` | Nothing to build. Agents already get the same documents. But the host must grant a shell, which is far more authority than checking needs, and each agent re-learns flags and exit codes from the guide | Rejected as the only answer: it is the authority argument of the Context. It stays fully supported; the server is an addition |
| **C. The language server only** | Nothing to build. But LSP has no tool-call model: diagnostics are pushed per open document, repairs are code actions on a range, `explain` and a whole-package `fix` have no request. Agent hosts call MCP tools, not LSP requests | Rejected: the wrong protocol for the caller |
| **D. A separate repository and binary** | A second binary that drifts in version from `una`, as ADR 0063 rejected for the LSP (`0063:79`); it would shell out to `una` (no gain over B) or link the compiler crates, which are `publish = false` (`Cargo.toml:10`) | Rejected |
| **E. HTTP transport** (streamable HTTP) | A listening socket: network authority the toolchain otherwise never has (`spec/30:299`), plus origin checks, authentication and DNS-rebinding defenses | Rejected for this record. A host that needs it can run the stdio server behind its own bridge |
| **F. The official Rust SDK crate** | An async runtime and its dependency tree enter `Cargo.lock`, which has none today; an allowlist ADR; a supply-chain review of every crate it pulls, for a subset of six methods | Rejected, as ADR 0063 rejected `lsp-server` and `lsp-types` (`0063:80`) |
| **G. Tools that run programs** (`test`, `run`) | Grants from a peer's message, or a fixed grant set that a person must still reason about per project | Rejected for this record (rule 2.5) |

## Conformance tests

Scripted sessions run the server in process, messages in and out compared as JSON, as `crates/una-lsp/tests/session.rs` does for the LSP. None is written yet.

**Must hold:**
1. **Equality with the CLI.** For each tool and each example package of `examples/`, `structuredContent` equals the document `una --json <command>` prints in the root, and `isError` matches its exit code. Includes a package with a refuted obligation and one whose obligation ends `unknown` (U5002 under a tiny wall-clock limit given at start): `isError: true`.
2. **No write by default.** `fix` and `fmt` without `write` leave every file's bytes and modification time unchanged; with `write: true` they write what `una fix` and `una fmt` write.
3. **Protocol.** `initialize` returns the pinned revision; `tools/list` returns the table of rule 1.3; an unknown method is -32601; `notifications/cancelled` during a tier-1 `check` ends its solver children (no child survives the call) and returns an error, not a document.
4. **U8001.** A forced panic in a command returns the U8001 document with `isError: true`, then the server exits with code 3.
5. **No dependency.** The `cargo tree` test of rule 3.1; `supply-chain/crates.tsv` unchanged.
6. **No network.** On macOS, a session under a sandbox profile that denies all network access gives the results of test 1.

**Must refuse (JSON-RPC -32602, nothing read):**
- R1. `path` absolute; `C:\x` and `\\host\share` on Windows; `../x`; `a/../../x`; an empty component.
- R2. `path` naming a link that leads outside the root.
- R3. An unknown input key; `tier: 2`; `write: "yes"`.

**Must refuse as a usage error (`isError: true`):**
- R4. A package whose `src/` holds a link to a module outside the root, where `una check` of the same package follows it.
- R5. A file under the root whose manifest lies above the root.

**Must refuse at start (exit code 2):** a root that is `/` or the home directory.

**Transport:** a line past 1 MiB, a body past `MAX_VALUES` (2,048) or `MAX_DEPTH`, a line that is not JSON, input cut short: U7017 on stderr and the outcome of rule 3.4, as `crates/una-lsp/tests/limits.rs` and `refusal.rs` test for the LSP.

## Cards

Card numbers are given when the cards are filed. None starts before this record is accepted.

1. **Shared bounds pass.** Move the depth and value pass from `crates/una-lsp/src/transport.rs` to `una-diag`, with `una lsp`'s behavior and tests unchanged. Lane S (an input boundary; escalated by this record).
2. **`una-mcp`.** Transport (line framing, bounds, U7017), the methods of rule 1.2, the tool table `una-mcp/1`, the argument checks of rule 2.2, queueing, cancellation and the call time limit. Lane S.
3. **`una mcp` in the CLI and the confined loader.** `crates/una-cli/src/mcp.rs`, the command, the start-up refusals of rule 2.1, the in-process run of the five commands with captured output; the loader options of rule 2.3 in `una-project` (`package.rs` is on the lane S list) and the manifest search's stop at the root; the `mcp` key of `una.version/1`. Lane S. Depends on 1 and 2.
4. **Spec, guide and architecture.** The text of rule 7.2 to 7.4, and a changelog fragment. Lane D. Starts when card 3 has merged.
5. **Lane S path list.** Add `crates/una-mcp/` and `crates/una-cli/src/mcp.rs` to `ops/coordination/LANE-S-SPEC-2026-12-17.md`. Coordinator; before card 2 opens its pull request.

## Questions for the Owner

- **Q1. Accept a server at all, before 1.0?** (a) Accept and schedule the cards when slots allow, never ahead of the R0.6 performance cards (decision 90). (b) Defer the record to after 1.0. (c) Reject: agents keep the CLI. **Recommended: (a).**
- **Q2. Read confinement stricter than the CLI (rule 2.3)?** (a) Refuse links out of the root and manifests above it, as written. (b) Follow them as the CLI does, and confine only writes. **Recommended: (a):** the session's authority is the root, and the most secure option wins.
- **Q3. Resources.** (a) Tools only. (b) Also "Una, compact" as one resource, built into `una` so it matches the release. **Recommended: (a)** now; (b) by amendment if agents ask for it.
- **Q4. Tools in the first release.** (a) The five of rule 1.3. (b) Also the read-only `obligations`, `contract` and `report`. **Recommended: (a):** a smaller first review surface; the others are cheap to add later.
- **Q5. Refused roots.** (a) Refuse `/` and the home directory itself (rule 2.1). (b) Accept any directory. **Recommended: (a).**

Q1 to Q5: answered (a), Owner decision 173 (2026-12-21). Q6: answered (a), Owner decision 174 (2026-12-21).

- **Q6. Which MCP revisions (rule 4.3).** (a) `2026-07-28` and the last legacy revision `2025-11-25`, so hosts that still use the `initialize` handshake can connect: about one more method pair and its tests. (b) `2026-07-28` only: less code, but a host on the legacy handshake gets -32022 and cannot use the server until it moves. **Recommended: (a)**, and drop `2025-11-25` by changelog once the main hosts have moved.

## Not verified

- Nothing was built, run or measured: no `una`, `cargo`, Z3 or MCP host.
- **MCP itself: checked on 2026-12-21** against revision `2026-07-28` (stdio framing, `structuredContent` and `outputSchema`, `isError` against protocol errors, `notifications/cancelled`, version per request with -32022, roots deprecated, the server security MUSTs). Still not read: the meanings of the tool annotation hints (the tools page names them only as optional and untrusted), and the legacy `2025-11-25` `initialize` rules that Question 6 (a) would need.
- **The official Rust SDK's dependencies** (alternative F) were not listed; "an async runtime and its tree" is from memory.
- **In-process runs.** That `check`, `fix`, `fmt` and `explain` can run repeatedly in one process with captured output and no leaked state (thread-locals such as `HUMAN_STDERR`, `lib.rs:1017`; the current directory, which `una contract` reads, `lib.rs:2200`) was inferred from reading, not tested.
- **The list of reads outside the root** (rule 2.4) was assembled from the spec; there may be others (the temporary directory of a solver child, environment variables such as `UNA_PROOF_KEY` and `UNA_Z3_LIB`) that card 3 must enumerate.
- **The race of rule 5.2** (a link swapped after the check) is a known gap of rule 2, not a measured one.
- **Windows paths** (ADR 0143): the drive, UNC and `\\?\` forms of rule 2.2 follow the general rule; how `std::fs::canonicalize` behaves for them on the target was not checked.
- **Whether a macOS sandbox profile** could confine the server and still meet ADR 0124's outer minimum for its solver children (rule 2.8) was not tried.
- **Host behavior:** how Claude Code, Cursor and other hosts treat `readOnlyHint`, `isError` and `outputSchema` was not checked.

## Amendment (2026-12-24, Accepted): the code, `server/discover` and a cancelled call (#3421)

- Status: Accepted by the Owner on 2026-12-25 (decision 212). The accepted text of this record above this amendment is unchanged; where they differ, this amendment governs.
- Issues: #3421, #3422, #3423.

### 1. The code is U7018

ADR 0145 rule 9, accepted on 2026-12-10, gives U7017 to the warning on a package of an edition that an accepted plan retires. ADR 0121 rule 16 (e) and ADR 0144 name it with that meaning. The code of this record is the next one, U7018.

- **Rule 5.3, old:** "The next free code of the project domain, U7017 (`spec/13:279` ends at U7016), "a message of the client that `una mcp` refuses", with the shape of U7016 and its `limit` key."
- **Rule 5.3, new:** "The code U7018 of the project domain, "a message of the client that `una mcp` refuses", with the shape of U7016 and its `limit` key. U7017 is the code of ADR 0145 rule 9."

"U7017" also reads "U7018" in the four other places of this record that name it: twice in rule 7.2, once in the transport tests and once in implementation card 2. Rule 3.4 names no number and does not change.

### 2. `server/discover` is one of the methods

Revision `2026-07-28` says of `server/discover`: "Servers **MUST** implement it."

- **Rule 1.2, old:** "`ping`, `tools/list`, `tools/call` and `notifications/cancelled` (with `requestId`), under the revision of rule 4.3."
- **Rule 1.2, new:** "`server/discover`, `ping`, `tools/list`, `tools/call` and `notifications/cancelled` (with `requestId`), under the revision of rule 4.3. `server/discover` belongs to revision `2026-07-28` only. Its answer is fixed for a release: the revisions served, the `tools` capability, the name and version of the server, and its instructions. It holds no text of the project."

Every method that rule 1.2 does not name is still answered with -32601.

### 3. A call that the client cancelled gets no response

Revision `2026-07-28` says of a cancelled request, for the stdio transport, that servers "**MUST NOT** send any further messages for it".

- **Rule 5.2, old:** "A cancelled call returns a JSON-RPC error and never a partial document"
- **Rule 5.2, new:** "A call that the client cancelled gets no response, in either revision, whether it was running or waiting. A call that ends by its time limit or with the session gets a JSON-RPC error. Neither ever gets a partial document"
- **Conformance test 3, old:** "`notifications/cancelled` during a tier-1 `check` ends its solver children (no child survives the call) and returns an error, not a document."
- **Conformance test 3, new:** "`notifications/cancelled` during a tier-1 `check` ends its solver children (no child survives the call), and no response is sent for that call; the next call is served. A call past its time limit returns an error, not a document."
