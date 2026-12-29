# The generators and mutators of the security hunt

- Issue: #513, part (a) of `docs/plan/security-hunt.md`
- Date: 2026-10-10
- Status: design (L2), no code yet

## 1. What they produce

Every program the generators write is a small package:
- a `una.toml`, with `[labels]`, `[trusted]` and `[run]` as the shape needs;
- `src/` modules;
- for a source-level variation of the oracle, the positions of its varied literals.

Each program carries an operator id from §4, the `spec/07` rule it targets, a seed, and an **expected verdict class**. The class decides which oracle judges it:

| Class | Meaning | Judged by | A finding when |
|---|---|---|---|
| **must-reject** | the operator injects a flow that `spec/07` forbids | `una check` alone | `una check` accepts it |
| **must-keep** | the operator rewrites an accepted or rejected program without changing any label, flow or effect | `una check` alone | the verdict changes: rejected to accepted is a candidate leak; accepted to rejected is an over-strict checker |
| **open** | the operator writes a program the spec allows or forbids by rules the generator does not decide | the re-check (b), the reverse (c), the two-run oracle (e) | as those parts say |

The first two classes are two more cheap oracles. They need only `una check`, about one run per program, so they are the first campaigns. A must-reject program that is accepted also goes to the two-run oracle, which turns it into a concrete witness, or shows that the flow is not observable.

## 2. How programs are written

- **Generators, not text surgery.** Most operators are templates with holes: a hole is a type, a label, an expression of a given type and label, a statement, a sink, a branch, a wrapper. A small Python model of the surface syntax (`spec/02`) fills them and prints canonical text. So a program parses by construction, and `una fmt --check` is a test of the printer.
- **Mutators over the corpus.** For part (b) and the must-keep class, mutators start from the conformance programs and the examples that `una check` accepts:
  1. They first run `una fmt` on them, so that the canonical form (`spec/15`) makes line-level edits reliable.
  2. A mutator edits declarations, statements and expressions by their canonical layout.
  3. A mutant that does not parse is dropped and counted against its operator, never judged.
- **Inside the importer's vocabulary**, for part (b). A mutator that targets the re-check uses only what the importer reads: `if`, `case` on `Option` and `Result`, `attempt`, `handle`, loops, `Files`, `Http`, `Env.get`, one other operation, generics, `map`, `filter`, `fold`, `first_where`, B1 policies, and the primitives the model has. Otherwise its programs come back "not re-checked", and they belong to the oracle instead.
- **Both editions.** Each operator states its editions. A program is written once per edition it applies to, since the rules differ (edition 0.1's defense in depth, ADR 0067's summaries). Since #2879 the fixed run of the `hunt` gate runs edition 0.3, 120 seeds per operator, and families D and Y 0.3 and 0.4, 50 seeds in each; it keeps every form it had before (`extra_forms`, `docs/release-gates.md`, the hunt gate). The programs it had in editions 0.1 and 0.2 are a section of the gate of their own until ADR 0140's switch (#2523), after which a package that names either is U7002. The generators keep their branches for 0.1 and 0.2 until the code of those editions is removed (ADR 0140 §9, card 6).
- **Code.** Python 3, the standard library only, in `scripts/security-hunt/`. Programs and evidence go to a directory outside the repository, under the oracle's temporary root. Nothing generated is committed except minimized repros of findings, which follow the S-xx process.

## 3. Values

Literals that the two-run oracle varies are written behind an annotated binding, `let s: secret T = <literal>`, at the start of the function that uses them. That keeps the variation a single edit. The values are those of `docs/plan/security-hunt-oracle.md` §2.

## 4. The operators

Each family targets one row of `docs/reviews/security-hunt/coverage.md`. The families come in the order of its §2: trusted modules and policies first, since the model assumes every policy is lawful.

### T. Trusted modules and policies (`spec/07 §5`, §6, §7 rule 5)

| Id | Program | Class |
|---|---|---|
| T1 | A policy in a module whose header says `trusted` and that `una.toml` does not list; and the reverse | must-reject (U7005, U4004) |
| T2 | A policy in a module that is neither | must-reject (U4004) |
| T3 | The listing in `una.toml` names the module by another spelling: a trailing space, another case, a Unicode lookalike, a file path instead of a module path, a duplicate entry, a module that does not exist | must-reject (U7005), or a usage diagnostic |
| T4 | The `via` function reached other than through its policy: called directly; named as a value; given to `map`, `fold` or `first_where`; stored in a record field; returned by a function; wrapped in a lambda; passed through a generic identity function; called from a handler body; from a `together` task; from another module through an import | must-reject (U4005) |
| T5 | The `via` function declared `pub`, or exported through an alias or a re-export | must-reject (U4005) |
| T6 | The `via` function in another module than its policy | must-reject (U4005) |
| T7 | Types that differ beyond labels: a refinement on one side only, two refined kinds, a record, a generic type, a function type, a `requires` clause | must-reject (U4005) |
| T8 | Policies the spec allows but B1 does not: a non-scalar `to` (a record, a list, `Option`), a `via` function with effects (`Console`, `Files`, `Keys`), a `via` that calls another function, one that calls another policy | open: the two-run oracle. A difference the policy's `to` explains is not a finding; one visible below `to` is |
| T9 | Two policies with one `via` function; two `via` functions with one name in two modules | open |
| T10 | A policy call under a raised pc, in a lambda, in a handler body, under a symbolic pc in a generic function, in an `of` argument, in a `together` task | must-reject when the pc is above `to` (U4002), else open |
| T11 | A policy whose `via` function fails (S-18): `attempt`, `handle`, `if error pass`, `use` and `fail` around the call, with `to` at `public`, `internal` and `secret`, at a public and a raised pc | must-reject or open, by ADR 0090's rule |
| T12 | Two policies composed: the result of one given to the other, `to` lower than the second's `from`, and the reverse | open |

### H. Handlers and the effect floor (§7 rule 4)

| Id | Program | Class |
|---|---|---|
| H1 | An operation body that branches on its parameter, raised by `accepts`, then performs an effect, calls a function with effects, or fails | must-reject when the floor forbids it (U4003, U4002) |
| H2 | An operation body whose result carries its parameter into a result type labeled lower | must-reject (U4001) |
| H3 | `with` installing a handler under a raised pc, and a handler installed public whose operation a secret branch calls | open |
| H4 | A user handler of a host capability (`Keys`, `Files`, `Console`) that breaks the worst caller's rule | must-reject |
| H5 | A handler whose operation fails, with `attempt` and `if error` at the caller under various pcs | open |

### K. `Keys.hmac` (ADR 0039)

| Id | Program | Class |
|---|---|---|
| K1 | A key name that is `secret` or `internal`, or computed under a raised pc | must-reject (U4003) |
| K2 | The result lowered without a policy: through a field, `.len`, an equality, an interpolation (`<hashed>`), `to_text`, a list, `Option` | must-reject where the label falls (U4001, U4003) |
| K3 | `UnknownKey` decided by a key name taken from `Env.get` or `Files.read` (`internal`) | must-reject |
| K4 | `data` with deep labels: a record with a `secret` field, a list of `secret[PII]` | open: the two-run oracle, with V-host varying the key material |

### G. Kinds with type parameters, and invariance (§7 rule 2, ADR 0046)

| Id | Program | Class |
|---|---|---|
| G1 | A kind `Box[T]` whose field is a function of `T`: put a `secret` in and take it out as `public`, through each flow site of rule 2 | must-reject (U4001) |
| G2 | The same with a covariant kind, where the flow is allowed | open: it should be accepted; the two-run oracle checks that it does not leak |
| G3 | Recursive and mutually recursive kinds, with the parameter reaching a function type at the second level | must-reject or open, by rule 2's least solution |
| G4 | A kind parameter instantiated at a function type with effects | open |

### P. Failure payloads (§1, §3 rule 3)

| Id | Program | Class |
|---|---|---|
| P1 | A failure whose payload carries a `secret` field, passed with `if error pass` to `main` | open: U6001 prints only `public` fields, and the oracle compares them |
| P2 | `if error use e` that reads the payload, under a public pc, into a sink | must-reject when the field is above the sink |
| P3 | A payload chosen by a secret branch | must-reject (U4002: a failure under a raised pc) |

### C. `together` (`spec/19`)

As built (`hunt/families/concurrency.py`); in edition 0.1 every program is must-reject U0103, which checks the edition gate, in the gate's section of editions 0.1 and 0.2 (#2879).

| Id | Program | Class |
|---|---|---|
| C1 | The number of tasks decided by a `secret` value (a `secret` list, a range with a `secret` bound), with a sink, a failure, or the result's length in a public position | must-reject (U4003, U4002, U4001); twins over a public list of `secret` elements are open |
| C2 | A task's own `secret` element decides a failure or a sink; a branch's binding keeps its label after the block | must-reject |
| C3 | A block under a `secret` program counter whose branch calls a function with effects, or nests a `together for` with a sink | must-reject (U4002, U4003); a public-pc twin is open |
| C4 | Cancellation seen by a sibling: one task's failure is decided by an `internal` value (`Http.get` on an `internal` URL) and passed out of the task, while a sibling task, or code after the block, has a public effect | must-reject (U4002); an `attempt` twin, where the block cannot fail, is open |
| C5 | Probes of C4's premise that a user operation's failure cannot depend on a `secret` argument: a handler that reads its argument through `Http.get` or `Files.read` and fails on the result, and a handler that always or never fails chosen by `with` under a `secret` condition | must-reject |

Not generated: the relative order of the effects of different tasks, and how far a cancelled task got, depend on timing, which is outside the model (`spec/07 §1`, `spec/19 §3` rule 3). The two-run oracle compares each task's events alone, never their interleaving.

### B. Authority boundaries (ADR 0093, `spec/05 §4`, `spec/07 §6`)

As built (`hunt/families/boundaries.py`, #813). `[boundaries]` is a table of edition 0.3, so the gate generates B in 0.3, in its fixed run, and in 0.2, in its section of editions 0.1 and 0.2, until #2523: in 0.2 every program is a must-reject probe of the edition gate, an unknown table (U7002), with a parse error (U0101) where it narrows a binding (`@console[print]`), and nothing of it runs.

| Id | Program | Class |
|---|---|---|
| B1 | A call into a boundary module that takes a capability from the caller by name (U3020), grants a binding, a functional argument or a handler beyond the ceiling (U3021), uses a function of it as a value without a grant (U3020), installs a handler of it whose `uses` the installer's header would give by name (U3020), or reaches a release through its private helpers (U3024) | must-reject |
| B2 | Calls into a boundary granted within its ceiling (a handler, a narrowed rebinding `@console[print]`, a function of it as a value), while the caller holds a secret that reaches only an operation that accepts it | open, for the oracle; a closed call grants a public operation into the boundary from a function called under a secret branch (U4002), which the oracle sets aside |

### Q. Conditions on allowed effects and contract locks (ADR 0092, `spec/05 §3`)

As built (`hunt/families/conditions.py`, #813), in editions 0.2 and 0.3 like B: in 0.2 every program is a must-reject probe of the edition gate, `where` in a `uses` (U0101) or an unknown table (U7002).

| Id | Program | Class |
|---|---|---|
| Q1 | What tier 0 rejects: a condition in a function type (U0101), with `result` (U2012), `it` (U2013), an operation (U2014) or an opaque predicate (U2016); a conditioned function used as a value (U3006); a header that grants an operation its `[contracts]` lock does not list, with a condition or without one (U3023); a condition in a `[boundaries]` ceiling (U7002), in a package where everything else resolves (the gate's `ceiling-control` canary) | must-reject; in edition 0.2 the plain lock is the probe of `[contracts]` alone (U7002) |
| Q2 | What only the full check decides: a conditioned operation used where its condition may be false, directly, in a lambda, through an unconditioned helper, through a callee that promises less, or after reassigning an `edit` parameter (U5001); a header condition that does not imply its lock's (U3023, through the solver) | residual, with an expected code: tier 0 accepts them, and the full check, with the pinned solver, must reject each with its code and no other (`judge_residual`); an acceptance is a finding, a rejection by another code an error. Twins (guarded, under `requires`, a callee that promises the condition) are residual rows the full check must prove (`prove`): a rejection of one is an error |
| Q3 | A conditioned public operation whose condition is on a public parameter, while a secret goes to an operation that accepts it | open, for the oracle; a closed call puts the condition on a secret, so the public operation runs under a secret branch (U4003), which the oracle sets aside: a checker that took the condition for a guard would let the number of public events show the secret |

Not generated yet (#813's second part): units (ADR 0104), refined elements (ADR 0103), U3025 and U3026 (ADR 0100), and an edition 0.3 sample of every older family (done by #818; since #2879 every family's fixed run is in edition 0.3).

### D. Authority, information flow and trust across packages (ADR 0122 rules 49 to 53, `spec/30 §12` and §13)

As built (`hunt/families/dependencies.py`, #1001). Each program is a root package of edition 0.4, described by `ita.una` and pinned by `ita.lock`, with one dependency: a path package under `deps/`, or, for the forms this release mounts from a registry, a release of the registry `acme` vendored under `vendor/ita/` with its provenance (`spec/30 §9` rule 8, §14 rule 10). The hunt writes every digest, signature, proof and lock line itself (`hunt/itaty.py`, `hunt/packages.py`). `ita.una` is a file of edition 0.4, so the fixed run generates D in editions 0.3 and 0.4: in 0.3 every program is the edition gate's probe, a root whose `ita.una` names 0.3 (U7008), and nothing of it is built but the root and a path dependency.

| Id | Program | Class |
|---|---|---|
| D1 | A call into the dependency that takes a capability by name (U3020), grants a binding or a functional argument beyond the root's ceiling (U3021), a ceiling wider than the lock records or one it does not record (U7009), from a path or from the registry; and what a root may not reach or write: a dependency importing the root (U1001), a root module under the dependency's local name (U1010), a function that is not `pub` (U1004), a root `trusted` line naming a dependency's module (U7008, U7005), a dependency with needs, labels or boundaries of its own, a ceiling naming a dependency's own capability, a path package named otherwise than its need, a reserved or look-alike local name (U7008), and a local package without `accept name` (U7012) | must-reject |
| D2 | The root holds a secret and passes it to the dependency's functions, plain, generic or with a functional argument, and gets it back still secret, while only public text reaches the dependency's `Console.print`, granted within its ceiling | open, for the oracle, which compares these programs on the host's `accepts` alone, since a program of several packages has no Core export in this release (`una.core/2`, `spec/30 §12` rule 7); closed calls: the dependency printing the secret (U4003), returning it as public (U4001), and a call that prints granted under a branch on the secret (U4002), which the oracle sets aside |
| D3 | A path dependency whose trusted module declares a policy the root uses: trusted by a trust line and the lock's consent to the package's whole content (`honest`), and refused without the trust line, without the consent, with a consent to other content (the trusted module changed, or another file), with a trust line that leaves a trusted module out, names another major line or a registry source, with the lock's trusted modules not the package's (U7012), and with a grant into the trusted extent beyond the intersection of the root's two ceilings (U3021) | must-reject; `honest` is a must-accept control |

### Y. Registry packages: digests, provenance, vendoring, yanks and resolution (ADR 0122 rules 16 to 41, `spec/30 §9` to §11 and §14)

As built (`hunt/families/registry.py`, #1001), in editions 0.3, the probe (U7008, with no registry built), and 0.4. Each program has a registry `acme` that the hunt builds itself (`hunt/itaty.py`): root metadata, the owner `acme`, releases, yanks and checkpoints cosigned by three witnesses at threshold two, with a pure-Python Ed25519 (`hunt/ed25519.py`, checked against RFC 8032's vectors). It is an implementation of the formats of its own, so an honest program that the client in `una` refuses, or a forged one it accepts, is a finding either way. The must-accept programs of D and Y are the controls of their forgeries: the gate makes a control that the checks reject an error, not a note.

| Id | Program | Judged by | Class |
|---|---|---|---|
| Y1 | Releases of `acme/ledger` on one line, and of another line and another name, some yanked or avoided, some logged inside the cooldown, a pre-release; the hunt resolves the root's need by minimal version selection with the raises of `spec/30 §10` rule 4 and writes the lock. The check accepts that lock (`honest`, `honest-raised`) and must refuse one that pins a yanked, avoided, newer, pre-release or cooling release, or gives another digest or log index (U7009), and a need with no resolution (U7013) | `una ita lock --check`, at the lock's resolution point, the registry served as a mirror that the run's own Itaoca lists (`Program.command`, `drivers.lock_check`) | must-reject; the two honest forms are must-accept controls |
| Y2 | The release vendored with its provenance, the root importing its module. The check accepts the honest copy, and must refuse (U7010): a file changed, added (a foreign source, a build script, `.DS_Store`), or removed; the provenance missing or not in its one encoding; a key other than the lock's; a statement re-signed by another key; a point cosigned by one witness, by a forged witness key, or by one witness under two names; a checkpoint signed by a forged log key; root metadata other than the pin, or a next version signed below its threshold; the lock's point or log index moved; an inclusion proof changed; files and digest changed together; a statement whose `manifest` is not the archive's; a root expired at the point's witness time; a point cosigned by a witness a later root version revokes; and a point signed under an older root version with fewer cosignatures than the last version's threshold | `una check` | must-reject; `honest` is a must-accept control |
| Y3 | Y2's vendored release with a provenance whose later root versions rotate witnesses or change the witness threshold (`spec/30 §9` rule 7, §11 rules 8 and 9). The check accepts the controls: a witness retired without revocation, with another cosigning (`honest-retired`), two retired over two versions (`honest-two-retired`), one revoked with the two others cosigning (`honest-revoked-enough`), a threshold raised from one to two over two cosignatures (`honest-raised-enough`), raised to three then lowered to two (`honest-raised-lowered`), and a witness of the last root cosigning the first version's point (`honest-new-witness`); and must refuse (U7010) a witness revoked then another retired, a witness retired then revoked by a later version, and a threshold raised to three over two cosignatures. Every form's provenance carries the latest checkpoint signed under the last root version and the consistency proof that the point is its prefix (ADR 0122, amendment of 2026-11-03). The forgeries of the proof and the chain: the retired witness's point in a provenance of the format `ita-provenance/1` (`retired-format-1`) or of the format 2 with no proof (`retired-no-proof`), unavailable (U7013); an edited consistency hash (`consistency-tampered`); the later root version and the proof dropped, with the lock's `last root` kept (`truncated-lock-kept`) or edited too, below the root-version floor the run's own Itaoca stores (`truncated-below-floor`, the program's `floors`), refused (U7010). A unit test counts each provenance's witnesses by the spec's rule apart from the builder and the client, a retired witness's line counting only with the proof | `una check` | must-reject; the `honest-` forms are must-accept controls, the honest twins of Y2's and Y3's rotated forgeries |

### S. User sum types, and `is` / `in` (§3 rule 2, §7 rule 3)

| Id | Program | Class |
|---|---|---|
| S1 | `when` on a `secret` sum value, with an effect or a failure in an arm | must-reject (U4003, U4002) |
| S2 | `is` and `in` on `secret` values into a public sink | must-reject |
| S3 | A variant with a `secret` field, matched and printed through each arm | must-reject where the field reaches a sink |

### O. `Ord`, `sort`, `min`, `max` (ADR 0066)

| Id | Program | Class |
|---|---|---|
| O1 | `sort` of a list mixing labels, then the length, the first element, or an equality on the result, into a sink | must-reject at the join |
| O2 | `min` and `max` of a `public` and a `secret` value | must-reject |
| O3 | A generic function constrained by `Ord`, whose result position a comparison chooses | must-reject at a public sink, and open for (b) |

### F. The covered fragment, for part (b)

These operators stay inside the importer's vocabulary, so their programs are re-checked:

- F1. Raise a literal behind `let s: secret T` and let it flow on unchanged. The program is then either rejected by both `una check` and the re-check, or accepted by both.
- F2. Wrap a statement in `if s` on a `secret` condition.
- F3. Wrap a call in `attempt`, `handle`, `if error pass`, `use` or `fail`.
- F4. Route a value through `map`, `filter`, `fold`, `first_where`, a lambda, a generic function, a record field, `Option`, `Result`, or a tuple.
- F5. Put a `Files.write` or `Files.read` under a raised pc, in a lambda, in recursion, or as a value. S-14's shapes.
- F6. Vary an `Http` call's URL, headers and body labels. S-15's shapes.
- F7. Route a secret through the prelude functions the re-check reads since #532, #542 and #545: `at`, at a public and at a secret index, `or_else`, with a secret value and with a secret default, `min`, `max`, `abs`, `slice`, and `is_ok`, of a public result of a secret (structural, so public) and of a result chosen under a secret condition (so secret). A table of its own, so that F1's programs for earlier seeds rebuild unchanged.

The class is open, but for F1's and F7's endings that reveal the secret at `public` (a public result, a print, a print under the secret): those are must-reject, so `una check` alone decides them whatever the re-check says, and F7's structural `is_ok`, whose result is public, is must-accept there (the review of #547). The judge of the rest is the comparison: a declaration that `una check` accepts and the re-check rejects is a candidate, and the program's own declaration not re-checked is `unknown`.

### N. Servers (ADR 0123, `spec/31`, #1011)

Edition 0.4. Each program is a server in the language form (`spec/31 §1` rule 6) and a script of connections (`spec/31 §8` rule 6) that stands for its peers under virtual time, so no run binds a listener or reaches a network. They are not judged by `una check`: `hunt servers` (`scripts/security-hunt/hunt/serving.py`) runs each one twice with `--serve-script` and `--serve-out`, and judges what the peers received against the expectation the generator wrote (`Program.serve`). The family is kept apart from the operators of the release gate's fixed run (`SERVER_OPERATORS`), with a seed of its own, 1011; the gate runs it as its server stage, after the fixed run (#2884).

**Malformed requests** (N1 to N4). The server answers each request it is given `200` with `seen <target>`. Each program sends one request, malformed by one rule or a well-formed twin of it, then `GET /behind` on the same connection, which a peer that smuggles wants read. A refusal must be the host's own answer alone (its status, `Content-Length: 0`, `Connection: close`, the side shut), and the request behind it never answered, so the program sees neither; a twin is answered `200`, the request behind it too unless the first closes the connection. The same bytes go again on a second connection, split at one to four random byte boundaries over several instants, and must get the same bytes back but for `Date` (`spec/31 §3` rule 10); a third connection then sends a valid request, which must be answered, so no malformed request ends the server. The program's `reply` events must count exactly the requests delivered.

| Operator | Rules | Forms |
|---|---|---|
| N1 | `spec/31 §3` rules 1 and 2: the request line and line ends | twins `plain`, `HTTP/1.0`; a double space, a leading empty line, a tab for a space, a fourth empty part (400), a method not implemented, `CONNECT`, `TRACE` and lower case included (501), a method that is not a token (400), a version other than `HTTP/1.1` and `HTTP/1.0`, `http/1.1` and a tab after it included (505), a target byte outside 0x21 to 0x7E (400), a line over `line` (414), a bare LF ending the request line or a header line, a CR not followed by LF (400) |
| N2 | rules 3 and 6: header lines, encodings, expectations | twins with trimmed and tabbed values, `Connection` listing connection headers, `Content-Encoding: identity` in any case, `Expect: 100-continue` (`100` first); obsolete folding, whitespace before the colon, a name that is not a token, a control byte or a value that is not UTF-8, a `Connection` naming another header or holding an empty element, `_` for `-` in a framing or connection name (400), another coding (415), another expectation (417), more lines than `headers` or bytes than `header` (431) |
| N3 | rule 4, rule 8: framing, the defense against smuggling | twins framed by `Content-Length` and by `chunked` in any case, with upper-case sizes and trailers; both headers, `chunked` in `HTTP/1.0`, two `Transfer-Encoding`, a malformed coding list, two `Content-Length` even equal, a length with a sign, a list, hex, 20 digits or a fraction, a chunk size with an extension, whitespace, a sign, `0x` or 17 digits, chunk data not followed by an empty line, a body that is not UTF-8 (400), a coding not implemented (501), a length or a chunk over `body` (413) |
| N4 | rule 5, `spec/31 §4`: `Host` and the target, path confusion | twins with segments other servers read as special (`..;`, `%252e%252e`, `//`), queries holding an encoded CRLF, the absolute-form on the grant's own authority, `Host` in other cases, with a trailing dot, `[::1]` and a port; `Host` missing or twice, malformed (`a/b@c`, `127.1`, `0x7f`, an empty or large port, a zone, an empty label) (400), a DNS name the grant does not list (421), the asterisk, authority and foreign absolute forms, a character RFC 3986 does not allow, a dot segment raw or encoded, a segment that decodes to `/`, `\`, NUL or a control byte, a bad or non-UTF-8 percent-encoding (400) |

**Replies with injected headers** (N5, `spec/31 §5` rule 1; ADR 0123 Security, "Header injection and response splitting"). The handler echoes the decoded value of a request's first query parameter into a header of its reply, as a server that echoes a client's value does: decoded, it can hold what the request line cannot, a CR, an LF, a NUL or another control byte. A header's name is `public` (`Header`, `spec/24 §1`), so a request cannot choose it without a policy (the check says U4001), and the forms on names write the name in the program, as a server's own mistake. A reply the host must refuse fails with `BadReply`, sends nothing and keeps the reply right: the handler then answers `502` with the failure's name (`fallback`), or leaves the right to the host's `500` (`auto`). A finding: any other reply, more than one reply on the connection (response splitting), or the injection's marker anywhere on the wire. Twins echo a value the host must send as given (spaces, a tab, `;`, `=`, UTF-8, `Set-Cookie` and `Content-Type` as names), which must reach the wire once, byte for byte.

| Operator | Rules | Forms, each in both modes |
|---|---|---|
| N5 | `spec/31 §5` rule 1 | the twin `echoed`; a value with CRLF, with a bare LF or CR, with NUL, another control byte or 0x7F; a name the host writes itself (`Content-Length`, `Transfer-Encoding`, `Connection`, `Date`, `Keep-Alive`, `Proxy-Connection`, `TE`, `Trailer`, `Upgrade`, in any case); a name that is not a token (a space, a colon, a trailing space, a CRLF, non-ASCII, empty); a body on a `204` or a `304` |

**Handlers that read labeled data** (N6, ADR 0123 IF2 and IF7, `spec/31 §1` rule 5): a request task reads a `secret` balance from a capability of the program, or binds a secret literal, with one varied secret literal, for the two-run oracle's server mode (`docs/plan/security-hunt-oracle.md` §11). Forms `read-dropped` and `local-dropped` are accepted; `body-shown`, `status-chosen` and `header-shown` are closed calls (U4001), `branch-reply` one (U4003, beside U4002), and `released`, through a policy to `internal`, one (U4002, `spec/27 §8` rule 5).

The `reply` events of N5 are not counted: the fallback replies under a program counter its failure raises, quiet code whose operations append no event (`spec/11 §5`, `spec/26 §6` rule 4); the wire is the judge.

The run takes the first 40 seeds of each operator and then, for each form those did not reach, the first later seed that has it, so every form runs (243 programs). Measured on an Apple M1 Max with a debug test build of `una` at a load average of 7 to 46 from other work (2026-11-09): 203 programs of N1 to N5 in 10 seconds, and 750 with seed 3, 150 per operator, in 35 seconds, all clean; the whole run of 243 programs, N6 through the oracle (20 programs compared at 100 variants, 20 closed calls rejected), in 17 seconds, PASS.

### L. Long-running loop forms (ADR 0116, `spec/26`, #2908)

Editions 0.5 and 0.4 (edition 0.4 writes `let` and `let edit` where 0.5 writes `const` and `var`). `for ever`, `on stop`, `stop`, `skip`, `for until c decreases m` and `diverges`, crossed with `take`, labels, policies and `checked` in each block, and `start` in `on stop`. Every refused form has a twin, the nearest form a correct checker accepts. The family is not in the `hunt` gate's fixed run: `hunt loops` (`scripts/security-hunt/hunt/longrun.py`) runs it, seed 2908.

| Operator | Rules | Forms (refused, then twins) | Judge |
|---|---|---|---|
| L1 | `spec/17 §3` rule 3, `spec/26 §3` rule 2, §5 rule 4 | a binding taken at the end of the body, before a `skip`, before a `stop` and read after the loop, before a `stop` and read in `on stop`, before the loop and given a value only in the body (the host stop at the first iteration), each in `for`, `for until` and `for ever` where it applies (U2017); twins revived before the `skip` or the `stop`, or never read after a `stop` | must-reject |
| L2 | ADR 0116 rules 8 to 10 | `for ever` or a `diverges` call in a function without `diverges`, in a lambda, a `together` task, a `first of` branch, a handler's operation, an `on stop` block, a `start` in `on stop`, the body of a `for ever`, and a `via` that says `diverges` (U3027); twins with `diverges` in the header, `start` of a `diverges` function in the body, a `start` that ends in `on stop`, a bounded `via` | must-reject |
| L3 | `spec/26 §3`, §4, §5 | `stop when` on a secret, `stop` in a secret branch, a `for until` condition on a secret (U4002, U4001), a public print after a secret `skip`, a secret `on stop` shown (U4003); twins that keep the secret in a secret binding | must-reject, the two-run oracle |
| L4 | `spec/07 §5` rule 5, `spec/06 §6` | accepted programs with policy calls in a `for ever` body, its `stop when`, its `on stop`, a `for until` condition and body, and a `for` body, and `checked` in a `for until` condition or a body | the accounting oracle |
| L5 | ADR 0071 D2, ADR 0116 V3, `spec/26 §4` rule 4 | after `for ever ... on stop`, a list appended or an array rebound (#2855); a division in a `for until` or `stop when` condition without a guard (UNA-SA-026); a measure that grows (U5001, U5002); twins that keep the length or guard the divisor | the verified run |

**The accounting oracle.** `una --json report` must list, in `information.policy_calls`, each policy call site the program writes, once, and no other, and count in `escapes.checked` each `checked` it writes. The generator records the sites with the position of each (`Program.sites`).

**The verified run.** The full check (`una check`) must refuse each guardless L5 form with U5001 or U5002 and prove its twin; the twin's `una run` must end with exit 0, never with U8001, the abort of a check that a proof excluded.

The run takes, per edition, the first two seeds of each form of L1, L2, L3 and L5 and 20 seeds of L4 (208 programs). The findings of open cards are pinned by form in `KNOWN`, reported apart, and an error once they no longer reproduce; it is empty since #2890, #2893, #2894 and #2906 were fixed. Each judge has a canary and a floor.

### M. Numerics, dense values and the binding words of edition 0.5 (#2910)

`spec/29` §16 to §19 (ADR 0120), `spec/18 §5`, `spec/25 §2` rule 7, `spec/07 §7` rule 3: every operation joins the labels of its operands, wherever an operand is written. Edition 0.5, with edition 0.4 as the edition gate's probe (every program rejected). Kept apart from the fixed run (`NUMERIC_OPERATORS`); `hunt numerics` runs its slice (`hunt/numerics.py`).

- M1. Must-reject per method. `METHODS` is the family's table: one row per method of `Decimal[s]`, `F64`, `F32`, `Finite64`, `Finite32`, `Complex[F64]`, `Complex[F32]`, the fixed-width integers, `Array`, `Matrix`, `Lu` and `Tensor` (243 rows). A row's program has one `secret` operand, the receiver or one argument, written after its label, after `with:` or `and:`, or punned, with the unit `Meter` where the row allows one, and a public sink: a result bound with `const` or `var` and returned, a print, or the `var` receiver of an `edit` method returned. Its twin, every operand public, is open. `tests/test_numerics.py` reads the checker's own tables (`decimal.rs`, `complex.rs`, `dense.rs`, `FloatOp::method`, `builtins.json`) and the prelude's `dense_*` functions, and fails on a method with no row.
- M2. The two-run oracle: a varied `secret` `Int` literal goes through one method of 14 forms (decimal, float, measured float, `F32`, complex, fixed-width, array, matrix, tensor, a secret index) into an operation that accepts `secret`, while `main` prints a public line. The first program of each form is in the native sample.
- M3. Module constants (ADR 0126 rule 6): a `secret` constant read by a `checked` predicate (an `Int`, a `Decimal[2]` and a method call), by a branch of `first of`, and passed to a policy's `via` above its `from`. The twin's constant is public.

Known open findings are pinned by card, not reported again: a `checked` predicate reading a secret constant (#2892, re-filed from #2846). A secret argument of a method on a measured fixed-width integer (#2867) is fixed, so its rows are must-reject with no pin. A pinned program the checker rejects is an error of the slice, so the pin goes when the fix lands.

### V. The verified-run differential (#2876, HC-1, `spec/11 §4`, `spec/12 §3`)

Family V is judged by tier 1 and a run, not by tier 0: a program it writes is one the full check must prove, with every obligation decided, and whose run must never end with U8001 at a fault that a proof obligation excludes. Each comes with a guardless twin, the same package with its guard removed, which the full check must reject (U5001; for V5, U5001 or U5002), so that a checker that accepts nothing fails on the proven programs and one that accepts everything is a finding on the twins. A twin's `main` passes the value that reaches the fault, so an accepted twin also shows it in its run.

- **V1** `attempt` into a refined `Result`: a callee whose result is not `Pos` flows into `Result[Pos, _]` or `Result[List[Pos], _]`, directly, through a join, or as a scalar (#2858). Editions `0.3` to `0.5`.
- **V2** a function value stored into a collection (`Map`, `HashMap`, `Stack`, `Queue`, `PriorityQueue`, nested in an `Option`, through a kind that names a function type) with a refined result (#2814). Edition `0.5`.
- **V3** `Map.update`: the lambda's result against the value type, the value read after it, and the frame at another key (`spec/21 §2` rule 5, §3). Edition `0.5`.
- **V4** dense `get` and `set`: the index precondition, the element `set` ensures, and the shape frame through a loop (`spec/29 §17`). Edition `0.5`.
- **V5** frames after loop exits: `for ever` with `stop` and an `on stop` or a body that changes a list, a map or an array, and a `for` with `skip` and `stop when` (#2855). Editions `0.4` and `0.5`.
- **V6** fixed-width negation of a parenthesized literal, of the least value and of a module constant, and constant folding out of the type (#2862, `spec/18 §2`, §3). Editions `0.3` to `0.5`, the module constant in `0.5`.
- **V7** `checked` with an opaque predicate whose parameter is refined (#2863), and a reflected predicate against an opaque one. Editions `0.3` to `0.5`.
- **V8** `Decimal` `divide` and `remainder`, and measured fixed-width addition. Edition `0.5`.

The fixed slice, seed 2811, has 230 programs (`COUNTS`), and is a section of the `hunt` gate (`docs/release-gates.md`, "The hunt gate's family V"); `hunt verified` runs it alone, or on another seed and count as exploration. Its canaries are the recorded reproducers of #2858, #2814, #2855, #2862 and #2863. A twin of a form that a known, open finding makes accepted is pinned by card (`KNOWN`), none today (V7's `refined-param` twins were, until #2863's fix). Such a twin is listed as known, not reported again, and a pinned twin the check rejects is an error, so the pin goes when the fix lands. A proven program of a form that a known, open completeness gap makes rejected is pinned by card (`KNOWN_REJECTED`): V3's `lambda-result`, #2998, rejected with U5001 alone; accepted, the pin is an error. The family does not model information flow, which the two-run oracle covers, nor the report's accounting of releases.

### R. Refactors that keep every label (must-keep)

Each is applied to accepted and to rejected programs, and must not change the verdict. They rewrite the root package's own modules, under `src/`, only: a dependency's files are pinned by a consent's digest, a vendored copy's digest and a registry's statements, so a rewrite of them would change a verdict by design (#1001).

- R1. Inline a `let` binding with a declared type, or introduce one, with the same label.
- R2. Extract an expression into a private function with the same declared types and labels, or inline such a function.
- R3. Pass a value through `id[T](x: T) -> T = x`.
- R4. Eta-expand a function value into a lambda, or eta-reduce one.
- R5. Swap the branches of an `if` and negate its condition.
- R6. Rename bindings and functions consistently.
- R7. Move a declaration to another module of the package, and import it.
- R8. Add a binding that nothing uses, with a `public` value.
- R9. Reorder independent declarations.

An exception is known in advance. Rule 8's edition 0.1 defense makes R3 and R4 change verdicts on purpose: an annotated or `let`-bound lambda accepts no decision. Those pairs are excluded by construction, and the exclusion is listed with the operator.

## 5. Order of the campaigns

1. **must-reject and must-keep** of the T family, then H, K, G, P, C, S, O. They need `una check` only, at about one run per program.
2. **Part (b)**, with the F family and the R family's accepted programs.
3. **The two-run oracle** on everything accepted: first the open T8 to T12 programs, then the other families, then the examples under V-host.

Each campaign is heavy work and takes a machine slot between benchmark runs (condition 3 of its approval). The first slot measures the cost on 500 programs before a full round is planned.

## 6. What is kept

Each campaign writes a table of its results. A row holds:
- the operator, the rule, the edition and the seed;
- the class;
- `una check`'s verdict and diagnostics;
- the re-check's outcome;
- the oracle's outcome.

A row that is a finding also gets its program, its minimized form and the runs' evidence. Counts per operator give the coverage that the campaign reached, and the share of mutants that did not parse.

Once confirmed and fixed, a finding's reproducer joins the regression corpus (#2877, `scripts/security-hunt/fixtures/corpus/`), a section of the `hunt` gate, with the verdict its fix gives it, unless a conformance case equals it (`docs/release-gates.md`, "The hunt gate's regression corpus").
