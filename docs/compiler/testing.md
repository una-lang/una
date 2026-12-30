# Testing strategy

Status: Normative for the reference implementation.

## 1. Layers

| Layer | Location | Purpose |
| --- | --- | --- |
| Unit | `crates/*/src/**` | Small functions: lexer states, unification, formula normalization |
| Conformance | `tests/conformance/` | One file per spec rule, positive and negative |
| Snapshot | `crates/*/tests/snapshots/` (insta) | Full JSON diagnostics, Core IR dumps, SMT queries, reports |
| Property | `crates/una-fmt/tests/` | Formatter idempotence and parse round-trip over every `.una` file in the repository |
| Serve scripts | `tests/serve/` | Connections, bytes, paced reads and closes at virtual milliseconds through the real server engine, with the bytes each connection received (ADR 0123 rule 21; `crates/una-http/tests/serve_scripts.rs`) |
| Serve runs | `tests/serve_runs/` | A server program of edition 0.4, checked at tier 1, run in the interpreter over the real server engine fed by a script of connections, with the bytes each connection received and the program's output and trace, and run again as a native executable under `--virtual-time` over the same scripted engine, through the test hook of a test build of `una-rt`, which must give the same bytes, output, completion and trace (ADR 0117 rule 12; ADR 0123 rules 1 to 4, 18 and 21; `crates/una-cli/tests/serve_runs.rs`). A case with `revealed.jsonl` also runs with the redaction of labels lifted for the server's events, which only the scripted engine can ask for, so the reduced trace form of ADR 0123 rule 1 is compared between the engines; a case with `secrets.txt` fails when a trace holds one of its lines |
| Live serve runs | `crates/una-cli/tests/serve_live.rs`, `crates/una-http/tests/serve_port.rs` | Programs that serve run on the real clock over loopback sockets, in both engines, through the plain `una run` and the executable of the plain `una build` (`spec/31 §1` rule 10), with the plain runtime: replies and keep-alive, the host stop's drain and the closed listener, a request still being read refused `503`, a `next` under a deadline refused by the checks (#2866), the hard stop's `503` to every right still held, no event for an answer of the host in any trace, and `--virtual-time` with a `serve:` grant refused; the traces of both engines compared with the HMACs of the run's random key set aside. The engine's own tests check the live `Port`: waits that take no request, end at a queued request, a deadline, a stop test and a host stop, `close`, the hard stop and the run's end (`spec/31 §6` rule 14) |
| End to end | `crates/una-cli/tests/` | The CLI and the ABI documents, the runtime, verification, determinism, the explain examples, the checkpoint demos, the example packages and the guide |

## 2. Conformance case format

Single-module cases are one file, compiled as a package containing only that module, with default `una.toml` settings and without the module path check (U1008). Multi-module cases are a directory with `una.toml` and `src/`, or, for edition `0.4`, with `ita.una`, `ita.lock` and `src/` (ADR 0122).

```text
tests/conformance/<area>/<case>.una
tests/conformance/<area>/<case>/una.toml
```

Areas: `syntax`, `fmt`, `names`, `types`, `authority`, `security`, `verification`, `runtime`, `examples`, `project`.

Each case starts with directive comments:

```una
-- test: capability reference cannot be bound with let
-- spec: spec/05 §6
-- expect: error U3005 at 7:13
module conformance.authority.cap_let

...
```

| Directive | Meaning |
| --- | --- |
| `-- test: <text>` | Required. One-line description |
| `-- spec: <ref>` | Required. The rule under test |
| `-- expect: ok` | No diagnostics at tier 1 |
| `-- expect: error <code> at <line>:<col>` | Repeatable. The set of reported errors MUST equal the set of expect lines |
| `-- expect: tier0-ok` | No diagnostics at tier 0; tier 1 not run |
| `-- expect: run-output "<text>"` | `una run` prints exactly this (repeatable, one per line) |
| `-- expect: test-pass` / `-- expect: test-fail "<example>"` | Outcome of `una test` |
| `-- grant: <spec>` | Grant passed to `una run` |
| `-- pending: M<n>` | Optional. The case is expected to fail until milestone `M<n>` (see "Pending cases") |

The runner (`cargo test -p una-cli --test conformance`) discovers cases, runs the compiler in-process and compares results. Each case is a test of its own, `case::<name>`, whose name is the case's path with `/` as `__` and every character other than a letter or digit as `_` (#1652); the test `conformance_suite` checks the layout below ("Discovery") and that the generated tests are the cases on disk, path for path. It runs `una run --json` when a case expects output, grants a capability or expects an error of the runtime domain, and `una test --json` when it expects `test-pass` or `test-fail`; the errors these commands report join those of `una check` for `error` expectations, and the relative paths of `files:` and `keys:` grants resolve against the case's directory. A case whose directives are malformed fails. The rules below define well-formedness and pending cases (ADR 0013); they fill gaps and change none of the meanings above.

### Directive block

1. The directives of a file are its leading lines of the form `-- <name>: <value>`: no indentation, one space after `--`, one space after the colon, no trailing whitespace. The block ends at the first line of any other form.
2. The names are `test`, `spec`, `expect`, `grant` and `pending`. Any other name inside the block is malformed. An unindented line starting with `-- <name>: ` for one of these names after the block is malformed, so a misplaced directive is never silently ignored.
3. The runner reads cases as bytes and requires the directive block to be valid UTF-8. A leading byte order mark and `\r\n` line endings do not affect directive parsing.

### Values and cardinality

| Directive | Per case | Value |
| --- | --- | --- |
| `test` | exactly 1 | non-empty text |
| `spec` | exactly 1 | `spec/NN §a`, optionally followed by `, §b` and further sections; the file `docs/spec/NN-*.md` and a heading `## a.` for each section MUST exist |
| `expect` | at least 1 | one of the forms in the table above |
| `grant` | any number | a grant spec of `spec/13 §5` |
| `pending` | at most 1 | `M1` to `M10` |

- `ok`, `tier0-ok` and `test-pass` appear at most once each.
- In `error <code> at <line>:<col>`, `<code>` is registered in `spec/13 §4`; `<line>` and `<col>` are 1-based decimal integers, the column counted in Unicode scalar values with the rule of `spec/13 §1` (ADR 0015), and they MUST denote a position of the file: an existing line, and a column at most one past its last character. Two identical `error` lines are malformed, because expectations form a set. Since a set would also match a diagnostic reported twice, the runner fails any case in which `una check` reports one diagnostic more than once, with the same code, span and message, whatever the case expects (#932).
- A single-module case is its own package root (ADR 0015), so its expected errors match diagnostics whose `file` is the case's file name, for example `cap_as_value.una`.
- `run-output` directives are compared in order, one per printed line; repeats are allowed.
- `test-fail` names a non-empty example; two identical `test-fail` lines are malformed.
- Quoted values accept `\"` and `\\` as their only escapes.
- `ok`, `tier0-ok` and `error` are mutually exclusive, and so are `test-pass` and `test-fail`.

### Multi-module cases

Exactly one `.una` file under the case's `src/` carries the directive block; the other files MUST NOT contain directives. In a multi-module case, `error` expectations name the file: `error <code> at <path>:<line>:<col>`, where `<path>` is relative to the case directory (for example `src/a/b.una` or `una.toml`), MUST exist, and MUST NOT contain `:`. Single-module cases keep `at <line>:<col>`.

### Discovery

Every directory directly under `tests/conformance/` MUST be one of the areas above; files there (such as `README.md`) are not cases. Inside an area, every `.una` file is a single-module case and every directory containing `una.toml` or `ita.una` is a multi-module case; any other entry is malformed. A run that discovers no case fails. Entries whose names start with `.` are ignored everywhere: at the root, inside areas and among the files of a multi-module case (ADR 0013, D6).

### Independence from the directories above

A single file takes the edition of the nearest `ita.una` or `una.toml` above it, however far up (`spec/30`, #1175), so a stray manifest above the checkout, above `CARGO_TARGET_DIR` or above the system's temporary directory would change the edition of every single-file case below it. The tests do not depend on what lies above them (#1560), with one exception. The runner and the tests that read the corpus or the examples in place (`cli.rs`, `core_symbols.rs`, `demo_scripts.rs`, `runtime.rs`, `test_declaration.rs`, `verification.rs`, `widening_repairs.rs`) read a copy of them below a seal, a `una.toml` of edition `0.1`, and the tests that write single files under a temporary directory (`explain_examples.rs`, `native.rs`, `recovery.rs`, `serve_grants.rs`, `unknown_names.rs`) seal that directory first (`crates/una-cli/tests/common/hermetic.rs`); `ancestor_manifests.rs` plants a manifest above both kinds of fixture and checks that every call site keeps its seal. The exception is `named_file_edition.rs`'s test of a single file with no manifest above it, which cannot be sealed by design: it fails with a message naming the manifest when one lies above the temporary directory. The repository holds no seal of its own, since a `una.toml` at its root would also be the package root that `una lsp` finds for its single files.

### Pending cases

`-- pending: M<n>` declares that the case is expected to fail until milestone `M<n>` of `plan/milestones-v0.1.md`, with `n` from 1 to 10. The runner validates every directive of a pending case and runs it like any other case, then classifies it:

| `pending` | Outcome matches all expectations | Result |
| --- | --- | --- |
| absent | yes | pass |
| absent | no | fail |
| present | no | pending: its test passes and prints the case's line of the runner summary (`pending M<n>  <path>  <test> (<spec>): <mismatches>`), so it does not fail the run |
| present | yes | fail, with the message `pending case passes; remove -- pending: M<n>` |

An expectation the compiler cannot evaluate yet (for example `run-output` before `una run` exists) does not match. A milestone is complete only when no case names it in `pending`, and no case may be pending at release (M10).

## 3. Solver tests

Tests that reach tier 1 require Z3 at the version in the repository's `verification.lock`. If the binary is missing or mismatched, they fail with U5003 and a message explaining how to install the pinned version. They are never skipped.

(ADR 0124.) From step 1 of that record, the solver is the Z3 built into `una` itself: a `una` built without it is a development build whose tier-1 tests fail with U5003, "this development build has no solver built in; run scripts/build-z3.sh". The library is built once per pin and toolchain by `scripts/build-z3.sh` from the tarball that `supply-chain/z3.lock` pins and the patches it lists, into a cache outside every worktree and target directory: `UNA_Z3_CACHE`, else `~/.cache/una/z3`, under a key that is the SHA-256 over the tarball's digest, each patch's digest in the lock's order, and the toolchain (the C++ compiler's and cmake's version lines and the machine), so a cold worktree never pays the 10 to 20 minutes of the build again on one machine. Each entry holds `lib/libz3shell.a`, `bin/z3` (the standalone front end from the same objects, for the `solver-identity` gate), `build-record.txt`, `configure.log` and `library.sha256`, the library's digest, written last, so that a half-written entry never counts. `scripts/z3-library.sh` computes the key (`scripts/build-z3.sh --key`), checks the library against `library.sha256`, refuses and rebuilds an entry whose bytes changed, and prints the library's path, which `scripts/local-ci.sh` and the release gates name to every cargo step by `UNA_Z3_LIB`; `cargo` alone needs `UNA_Z3_LIB` set to that path (`crates/una-z3/build.rs`). The Docker legs keep the cache in a named volume per architecture, `una-local-ci-z3-cache<suffix>`, mounted at `/opt/z3-cache` and kept across fresh target volumes: `scripts/local-ci.sh --linux` and `--linux-arm64` and the build container of `scripts/hunt-linux.sh` take the library from it by `scripts/z3-library.sh` and name it by `UNA_Z3_LIB`, and `scripts/local-release.sh` mounts it read-only for `scripts/release.sh`, which finds the library by the lock's digest and never builds it (#1902). Until the mirror release of the tarball exists, `UNA_Z3_SOURCE` names a local copy of it; `scripts/local-ci.sh` and `scripts/hunt-linux.sh` mount that file read-only into their containers and name it there too (`scripts/z3-source.sh`), and a value that is not a readable file fails the run. With no library and no way to build one, every one of these fails: none builds a `una` without the solver.

A fresh checkout is ready for the tests with one command, which builds the library when the cache has none for this machine's toolchain (a new C++ compiler or cmake changes the key, so an update of the toolchain builds it once more) and exports its path:

```bash
eval "$(scripts/z3-library.sh --export)"   # UNA_Z3_LIB=~/.cache/una/z3/<key>/lib/libz3shell.a
cargo test --workspace --locked
```

The gate runs the tests with `cargo nextest run --workspace --locked --no-fail-fast` and the documentation tests with `cargo test --workspace --doc --locked` (nextest does not run documentation tests); `cargo test --workspace --locked` runs the same tests. Under nextest every test is a process, and each test that links natively runs `cargo build -p una-rt`, which rewrites `libuna_rt.a` under the tests that read it. A setup script in `.config/nextest.toml` therefore builds the library once and sets `UNA_RT_PREBUILT`, which those tests honor by not building it again; a helper that builds the runtime library MUST check that variable. The tests that compare wall-clock readings (a name with `scale`, `scaling`, `linear`, `n_log_n`, `bounded_share`, `limiter`, `virtual_time`, `cube`, `cubic`, `constant_time`, `cost_the_same`, `does_not_depend`, `whatever_the`, `no_real_time`, `meet_the_deadline` or `meets_the_deadline`, and the tests of the binaries named `scaling` and `lsp`, whose stand-in solvers' handshake windows (ADR 0124 rule 4) also fail on a busy machine) each reserve every slot (`threads-required = "num-cpus"`), so no other test of the same run runs beside them. Three more tests join them by name (#1776): the three `una-cli::http_limits` tests that bound a whole run's elapsed time from above (a wait cut by `within` or by `--http-timeout`, a redirect under one at once), a claim about the wall clock that no processor time stands in for. The processor-time scaling test of `systems` overflow obligations, whose measured check starts a solver child per query, joined them while the handshake window was 2 seconds and runs beside the other tests since the window is 10 seconds (ADR 0124 amendment of 2026-11-09, accepted, #1791). They also run first (`priority = 100`): a test that reserves every slot waits until every running test has finished, so one in the middle of the run would leave the slots idle while the pool drains; run first, one after another, they find the pool idle, and the other tests then fill every slot (#1695). Processes outside the run still add load, so a gate runs with no other build or test on the machine. No test is skipped and no assertion changes. The pattern lists the timing tests known when it was written; a new timing test is named so that it matches, or the pattern gains a word. A scaling test that measures the processor time of the child it runs instead of the wall clock holds `cpu_time` in its name, which the pattern leaves out, so it runs beside the other tests (#1656): a child's user and system time stay what its work costs under load, with the same sizes, bounds and retries as before. The child runs under the POSIX utility `/usr/bin/time -p` (`crates/una-cli/tests/common/cpu.rs`; the Linux image of `scripts/local-ci/Dockerfile` installs it), which needs no `unsafe` code and no dependency; its reading has two decimals, so a run that reads under 0.4 s is measured again as enough runs in a row under one `time -p` to read 0.4 s or more, and the reading is their mean. A test whose measured work runs in its own process (a check, the interpreter) runs it in a child of its test binary (`cpu::in_child`: the test run again alone, with `UNA_CPU_TIME_CHILD` naming one measurement and a nonce, new for each child, that the parent holds in a file while the child runs, so that a value left in the environment fails a test instead of passing it) and reads that child's processor time; neither the elapsed time nor the test process's own processor time would do, since the latter counts every test thread beside it under `cargo test`. The two longest tests outside the exclusive group, `una-rt` `ffi::tests::every_entry_point_takes_any_word_in_a_run` (about 80 s) and the serve section's scaling test, start right after the exclusive tests (`priority = 90`), so that neither ends the run alone.

The tests that would otherwise loop over a whole corpus inside one test run one test per case, so that nextest spreads them over all cores (#1652): the conformance runner (`case::<name>`), the native differential (`interpreter::<name>` and `linkers::<name>` in `crates/una-cli/tests/native.rs`), the determinism test of §4 (`determinism::<name>` in `cli.rs`) and the Core IR export test (`core_ir::<name>` in `core_symbols.rs`). Their lists come from the build script of the dev-only crate `crates/una-test-cases`, which reads the corpus with the same code as the tests (`crates/una-cli/tests/common/case_lists.rs` and the runner's discovery), reruns when anything under `examples`, `tests/conformance` or `docs/reviews` changes, and fails the build on an empty list. Each file has a test that holds its generated list to the one on disk, entry for entry (`conformance_suite`, `the_generated_programs_are_the_runnable_programs_on_disk`, `the_determinism_targets_are_the_examples_and_cases_on_disk`, `the_core_corpus_is_the_packages_and_files_on_disk`), so a case is never left untested; the checks over the whole corpus that a loop made at its end are tests of their own: the lists of `tests/native` name runnable programs only (`the_native_lists_name_runnable_programs_only`), more than a hundred programs are compared by the two linkers, each failing when neither links it unless a list of `tests/native` names it, and the Core IR walk sees a plain symbolic label in place (`the_walk_sees_a_plain_symbolic_label_in_place`). A module file of a package that `ita.una` describes is exported inside a copy of its package, and its document must name the edition that the same export in place, in the checkout's package, names. A test of one case reads a sealed copy of that case alone, or of the package that holds it (`hermetic::checkout_case`). The generated tests are named after their case's path, so the timing pattern above leaves out the modules `case`, `interpreter`, `linkers`, `determinism` and `core_ir`: none of their tests compares wall-clock readings, and a word of the pattern in a case's path (`runtime__limiter_acquire`) must not stop the whole run while it runs.

On the real clock, a run in which the winner of a `first of` decides the outcome is not compared with the interpreter's line for line: native code runs the branches concurrently, so a losing branch may perform effects before the winner returns, and may or may not reach its `cancelled` event (`spec/27 §6` rules 3, 4 and 6, `spec/19 §6` rule 4, ADR 0117 rule 12). Such runs are compared for being ones the UAM allows under some timing: the `real_clock_race_*` tests of `crates/una-cli/tests/native.rs` run each of their programs fifty times natively, with one worker and with several, and once in the interpreter, and hold every run to the rules that no schedule changes (the winner's events first, the other branches' in index order, at most one `cancelled` event as a loser's last, the output's lines those of the events, `seq` with no gap); they compare no reading of time and require no particular outcome, so load does not change their verdict (#1516). The same programs under `--virtual-time` MUST agree exactly in both engines, which `a_race_has_the_same_winner_output_and_trace_in_both_engines_under_virtual_time` holds.

The development profile builds at opt-level 1 with debug assertions and overflow checks on, as at opt-level 0, so the tests run a faster `una` with the same semantics (#1697). The crates `una-rt` and `una-http` stay at opt-level 0, because tests read the symbols that a built program links and inlining removes some of them; the other crates that the runtime archive `libuna_rt.a` links (una-interp, una-sys, una-core, una-hash, cap, rustls) build at opt-level 1, and `una-link`, `object` and `sha2` stay at opt-level 3 (ADR 0124 step 3). The frames of native code are cranelift's and do not depend on this profile; the stack bounds documented for unoptimized Rust builds stay upper bounds. The release gates keep the unoptimized build: `scripts/sanitize.sh` and `scripts/release-gates.sh` export `CARGO_PROFILE_DEV_OPT_LEVEL=0`, and `scripts/local-ci.sh` passes it into the container of the Linux legs (0 when unset), so the steps that build the development profile (the AddressSanitizer steps and the canary of `sanitize`, `cargo test --workspace` of the `build` gate, the `mac`, `linux`, `linux-arm64`, `determinism` and `native` gates) build at opt-level 0 as before. The variable sets the profile-wide value only: `una-rt` and `una-http` stay at 0 and `una-link`, `object` and `sha2` at 3. The `--release` steps do not use the development profile, and the Miri step interprets MIR with `-Zmir-opt-level=0` among Miri's default arguments.

Without `UNA_Z3_LIB`, `cargo` builds a development `una` with no solver and the build of `una-z3` warns so; about 120 tests then fail with U5003. Changing `UNA_Z3_LIB` rebuilds `una-z3` and what depends on it.

A test harness that calls `una_cli` in its own process starts its solver children from the `una` of the same build (`target/<profile>/una`, under the feature `test-hooks`), a file it does not run from. The first launch of a newly linked executable costs the operating system's one-time work before the program's first instruction, more than a second for the debug `una` on macOS, so the harness runs its `una` once (`una --version`) before its first child, outside the child's 2-second handshake window, which starts at the spawn (#1278). A shipped `una` re-executes the file it already runs from and never pays that cost in the window.

(ADR 0124 rule 7, Question 6, #1364.) The outer-sandbox tests (`crates/una-sys/tests/solver_confinement.rs` and `crates/una-cli/tests/outer_sandbox.rs`, macOS) run `sandbox-exec` themselves. Under a sandbox that refuses a nested one, as some harnesses apply to the whole test process, they cannot test the outer sandbox, and they fail rather than pass. `UNA_SKIP_NESTED_SANDBOX_TESTS=1` makes them skip there instead, each saying so on stderr; the variable changes nothing where `sandbox-exec` works. No gate sets it: `scripts/local-ci.sh` and the release gates run the tests unsandboxed, and the `hunt` gate sandboxes `una` runs, never the test process.

(ADR 0124 step 2, #1207.) The tests run development builds, which embed no runtime: `una build` reads the runtime from `UNA_RT_LIB` or beside `una`, as `crates/una-cli/tests/common/native_build.rs` arranges, and a runtime file older than `una` still fails there with #203's hint. A release `una` links the runtime built into it, which `scripts/release.sh` embeds (`UNA_EMBED_RUNTIME`, `UNA_EMBED_RUNTIME_SHA256`) and `scripts/check-release.sh` checks. So that the tests reach that path, the feature `test-hooks` lets a development `una` stand a file in for the embedded runtime: `UNA_TEST_EMBEDDED_RUNTIME` names it and `UNA_TEST_EMBEDDED_RUNTIME_SHA256` the digest it must have (`crate::runtime_archive`). `crates/una-cli/tests/native.rs` builds with it, with `UNA_RT_LIB` naming a file that is no runtime, and requires the executable of a development build from the same runtime file; and it requires U8001, exit code 3, with no executable, for a stand-in that is missing or differs from its digest by one bit. No shipped `una` has the hook: `scripts/check-release.sh` refuses the marker of `test-hooks`.

## 4. Determinism tests

- Running `una check --json` twice on each example produces byte-identical output.
- Running with `RAYON_NUM_THREADS=1` and with the default thread count produces identical output.

## 5. Coverage expectations for v0.1

- Every code in `spec/13 §4` except U8001 is produced by at least one conformance case.
- Every typing rule in `spec/10` and evaluation rule in `spec/11` is exercised by at least one positive case.

## 6. Examples and the guide

- `crates/una-cli/tests/examples.rs` checks every package of `examples/`: canonical form, tier 1 with every obligation proven, every declared example passing, no trivial `ensures` in the report, and the output of `una run` for a package with `[run]`. It also checks that the examples together contain every construct of the language list of charter §5, one source pattern per construct, and that each pattern tells programs apart (ADR 0035 rule 1).
- `crates/una-cli/tests/guide.rs` checks each example's `README.md` (#586, #827). Its code is `sh` blocks, whose commands run, and `text` blocks, each of which names what it shows in its fence's info string:
  - `una="ARGS"`: what `una --color never ARGS` prints on standard output in a copy of the package. The command must exit with 0. The commands run in the README's order, in one copy shared by all of them, after `una run .`, `una build .` and `una check .`. The `una="run ."` block is the whole output of `una run .`, and of the native executable.
  - `file="PATH"`: an excerpt of that file of the package, a relative path inside it with no `..`.
  - `after="mistakes/N"`, beside one of the two: what the package shows after the change that the README's `N`th item under `## Common mistakes` describes. Any other value fails. The change is the files of `tests/fixtures/examples/NAME/mistakes/N/`, outside the shipped examples, each replacing one of the package's files, laid over a fresh copy of it. `una --color never check .` must reject the changed copy and print nothing on standard output. After a change, `una="check ."` is the only command: such a block is an excerpt of what it prints on standard error, anchored as an output is. A `file="PATH"` block is an excerpt of a file the change replaces. A change holds files under `src/` only, no hidden file or symbolic link, and each is the package's current file with one change, whose size, the lines it replaces and the lines it puts in their place, is pinned in `crates/una-cli/tests/guide.rs` (`CHANGES`), so an edit of the example, next to the change too, makes the change fail rather than go stale. Every common mistake has its change and a block of what the check prints after it, each block sits under the mistake it names, and every directory of changes is one its README shows.

  An excerpt is checked with one rule. With trailing spaces removed from every line, its lines are consecutive lines of the file or the output, except that a line that is exactly `...` stands for any number of lines, none included. It is the only wildcard. An excerpt of an output is anchored: it starts at the output's first line and ends at its last, unless it starts or ends with `...`. An excerpt of a file may be anywhere in it. An excerpt with no line but blank ones and `...` fails. So does a `text` block without a marker, with another attribute, or with both `una` and `file`, and a fence of tildes or an indented fence, which the check would not read. Every mismatch is listed together. The website shows the blocks unchanged: its renderer reads only the language and its own attributes.
- `crates/una-cli/tests/guide.rs` checks every block of `docs/guide/una-for-agents.md`: a `una` block is a whole module that checks clean at tier 1, or yields only the code its first line names (`-- fails with U####`); blocks after file paths form a package that checks clean; a `json` block parses and names a schema the CLI prints; each `una` line of a `sh` block exits with 0, or with the code of its `# exit N`, from the repository root or the directory of its `# in <dir>` (ADR 0035 rule 2). It also checks that every `una` block of `README.md` is copied from a checked file or checks clean.
- `scripts/no-libm.sh` checks that no part of Una reaches the C math library (#1092, `docs/release-gates.md`, the `build` gate). It reads release artifacts only, built for the check, since a test build unifies the features of dev-dependencies in and is not what ships: `scripts/local-ci.sh`, after its tests, runs `cargo build --locked --release -p una-cli -p una-rt`, then `scripts/no-libm-build.sh`, which links with `target/release/una` every runnable program of `tests/conformance/runtime` that `tests/native/unsupported.txt` does not list, chosen as the native differential chooses them, into a fresh `target/no-libm`, then `scripts/no-libm.sh` on `target/release/una`, `target/release/libuna_rt.a` and those executables. It asserts that the release graph holds none of num-bigint, num-integer and num-traits, which Una's own big integer replaced (#1093), and fails on any symbol of the C math library that the runtime or an executable leaves undefined, with no exception. The release `una`, which holds the Z3 solver, may also import the names of `scripts/no-libm-una.txt`, the solver's own, each tied to the objects of the Z3 library `UNA_Z3_LIB` names that the list names for it (#1277, #1953); the shipped Linux `una`, which links libstdc++.a statically, is checked at release by the trace of its own link (`scripts/check-release.sh`, `scripts/no-libm.sh --link-trace`), object by object; `una` built without the solver, which `scripts/no-libm-build.sh` builds into `target/no-solver`, is strict. `scripts/no-libm-test.sh` and `scripts/load-commands-test.sh` run the canaries of this check and of `scripts/load-commands.sh` before them: small artifacts built with the pinned `rustc` that must fail each check, in `una`, in the runtime and in an executable. The conformance package `tests/conformance/runtime/no_libm_run` gives it an executable that uses big `Int`, `F64`, text, lists and maps.

## 7. Memory budgets in native tests

Native tests link the debug build of `una-rt`. In debug builds only, the runtime reuses a freed slot only after 65,536 newer ones have been freed, so that a use after free is a fault and not a read of another object (#201). A program that frees many values therefore holds a fixed extra amount once about 65,000 values have been freed. One example is a `for` loop, which frees its state tuple at each iteration.

The debug memory budget credits part of that amount back (#1506). A heap credits the freed slots of its slot table past the most objects it ever held at once, but only the table capacity above twice the most slots a release build's table ever needed for that heap (its peak, and each import's reservation), or 4 slots. No growth of a release build's table goes past that bound, so the credited slots are never capacity a release build's table may hold. The free list and the rest of the table stay charged, and the credit of all heaps together is at most a quarter of the budget. What is guaranteed is only that the debug build is not charged less than a release build for the slots it credits. The two builds' tables can still differ, in either direction, by how their growth fell, so a debug run may need a different budget than the same run in a release build. A check reports U6003 before the allocator's hard ceiling of twice the budget, except after one allocation of more than three quarters of the budget between two checks.

Measured on a `List[Int]` built by `append` in a `for` loop (#878):

- **Debug builds:** a plateau of about 14 MB above the list itself. The smallest budgets were 2 MiB at 10,000 elements, 16 MiB at 100,000 and 24 MiB at 1,000,000.
- **Release builds:** linear, about 12 bytes per element at the peak. That is the list's 8-byte words, plus the old buffer while it grows.

The loop makes no copy at any size: `a_list_built_by_append_in_a_loop_is_never_copied_at_any_size` pins it through the debug copy counter.

The rule follows: a native test that sets `--max-memory` uses a budget above this plateau, or compares its outcome with `una run` rather than with a budget near the program's own size. To test a budget close to a program's data, build the data without garbage per iteration, for example with `together for`.

## 8. Gate tiers

The `tests` gate runs `scripts/gate-tests.sh`, in one of two tiers that `scripts/gate-tier.sh` chooses from the entries a change touches. Those are the entries of `git diff --raw --no-renames origin/main...HEAD`, plus what is staged, modified or untracked in the worktree, so that a merge-train worktree counts its merge. The base is always `origin/main`; no setting lowers the tier.

The gate does not run the copies of these scripts that the change itself holds. The harness check runs a launcher kept outside the repository, on the gate machine. It copies `scripts/gate-tests.sh`, `scripts/gate-tier.sh` and `scripts/gate-tier-selftest.sh` as `origin/main` holds them into a temporary directory and runs them on the worktree (`UNA_GATE_ROOT`). The log's second line says which copy ran. Only a change made while `origin/main` holds none of the three runs its own copies. A change to any of the three is full, and the full tier then also runs the change's own self-test with the change's own classifier.

**Full** is the whole suite of §3: `cargo build --locked -p una-rt`, `cargo nextest run --workspace --locked --no-fail-fast` and `cargo test --workspace --doc --locked`. The tier is full when any of these holds:

- `UNA_GATE_TIER=full` is set. The gate script of the harness sets it for the `security-fix`, `soundness-change`, `performance` and `release` workflows.
- The harness run that holds the gate (`UNA_HARNESS_GATE_HELD`) has one of those workflows, or its workflow cannot be read.
- The changed paths cannot be computed, or no path changed.
- An entry is a symlink or a submodule on either side (mode `120000` or `160000`), or changes its mode.
- A changed path is not normalized (a `.` or `..` segment, a leading `./`, a doubled `/`).
- A changed path is full either as written or in lowercase: a case-insensitive file system opens `SECURITY` as `security` and `Examples` as `examples`, so the higher tier of the two wins.
- A changed path is not one of the fast paths listed below. Among them:
  - runtime code: `una-rt`, `una-interp`, `una-codegen`, `una-http`, `una-sys`, `una-link`, `una-z3`, `una-itaty`;
  - soundness code: `una-check`, `una-verify`, `una-core`, and `una-syntax`, whose parser feeds the checker;
  - security code: `una-crypto`, `una-hash`;
  - `una-diag`, whose severity decides rejection and which defines the obligation status (`unknown` included), the codes and the safe writes;
  - `una-fmt` and `una-lsp`, which rewrite sources (formatting, quick fixes), and `una-report`;
  - supply-chain code: `una-project`;
  - the case lists `una-test-cases` and the conformance discovery they include;
  - every manifest and build script, and the files of a crate the rules do not name except its Markdown files (a `*.md` file outside the full directories above is fast; no code includes one);
  - a `una.toml` or `ita.una` at the root of `tests/conformance` or of one of its areas, which regroups the programs of the native differential;
  - every module of `una-cli` but the two of the standard library listing. Each of the others is on the check, build, run, serve, package, solver, grant, limit, contract, manifest, report or repair path;
  - the Cargo, nextest, toolchain, CI and supply-chain configuration, and `.gitattributes`;
  - every script under `scripts/` but the two below;
  - the security conformance cases (`tests/conformance/security`) and the adversarial review cases (`docs/reviews/*/adversarial`);
  - the test helpers shared by several suites (`crates/una-cli/tests/common`), and the native differential's own file;
  - any file the native differential reads by path or names as a corpus directory. That includes every example, since it reads the whole `examples` directory;
  - a corpus directory under `tests/` that no test source names;
  - a snapshot whose name does not start with the name of a test binary of its crate.

**Fast** runs the same three steps, with nextest limited to every test except two groups:

- The long suites:
  - the `una-cli` suites `native`, `release_gates`, `runtime`, `verification`, `serve_runs`, `serve_live`, `http`, `http_limits`, `outcome_redaction`, `guide`, `site_website`, `profiles`, `recovery` and `refined_elements`;
  - `una-interp::confine`;
  - every integration test of `una-http` and `una-sys`.
- The exclusive timing tests: the overrides of `.config/nextest.toml` that reserve every slot.

To that subset it adds what the change needs, less the exclusive timing tests, which run only on the quiet machine of the nightly and the release candidate even when the change edits their test file (ADR 0132 rule 18, class Q, #2558):

- the test binary of each changed test file, and for a snapshot (`<binary>__<test>.snap`) the binary its name starts with;
- `una-explain` and the `explain_examples` suite for a changed `una-explain` file;
- the `interpreter::` and `linkers::` tests of each changed program of `tests/conformance`;
- the `verification` and `runtime` suites for any change under `tests/conformance`, since they read the whole corpus;
- each skipped suite whose source names a changed file, or a directory above it, by a literal path that starts with a top-level entry of the repository (`docs`, `examples`, `tests`, `README.md`, `images`, ...), a bare directory or the prefix of a format string, and, for a changed file under `tests/<d>/`, each skipped suite whose source names `<d>` as a path segment or a string.

Every crate's unit tests except those whose names match the exclusive timing filter, the conformance cases, the Core IR and determinism suites and the documentation tests always run.

The fast paths are:

- documentation under `docs/` (including `docs/spec` and `docs/adr`; a change that also touches a full path is full), `*.md`, `changelog.d/`, `site/`, `formal/`, `images/`, `.claude/`, `LICENSE`, `.gitignore` and `.mcp.json`;
- the conformance cases outside `security`;
- the other test corpora under `tests/`;
- the test files of `una-cli` (but `native.rs`, `common/` and `conformance/discovery.rs`) and of `una-explain`, and the snapshots of `una-cli` named after one of its test binaries other than `native`;
- `una-explain`: the explanation texts of `una explain`, which no check, build or run reads;
- `una-cli/src/std_listing.rs` and `std_builtins.rs`. They render the standard library reference, and the `std_listing` suite holds them to the checker;
- `scripts/changelog-assemble.sh` and `scripts/demo/`. They are documentation helpers that no gate calls, and their suites, `changelog_fragments` and `demo_scripts`, run in the fast tier.

Both tiers first run `scripts/gate-tier-selftest.sh`. It classifies more than two hundred path lists, `git diff --raw` entries and conditions with `scripts/gate-tier.sh --paths` and `--raw`, so a rule loosened on `origin/main` fails every later gate.

The first lines of the gate log name the tier, the copy of the scripts that ran and the reasons. A fast log adds:

- the number of tests it did not run, the difference of two `cargo nextest list` counts;
- the sentence "the full suite runs nightly and before every merge of a security, soundness or runtime change";
- the filterset it ran.

`scripts/gate-tests.sh --plan` prints the tier and the filterset without running anything.

The harness gives the check one timeout for the whole script and kills only the script's shell when it expires. A watchdog therefore stops every step after `UNA_GATE_TESTS_BUDGET` seconds (default 5100), and the gate fails.

**Nightly.** The whole suite runs every night on the head of `main`, as a local scheduled job of the gate machine outside this repository.

- It runs the fixed commands of the `build`, `tests` (full) and `verification` gates itself, not through `scripts/gate-*.sh`, so an edit of those scripts cannot hide a failure there.
- It holds the gate lock of the harness while it runs.
- It skips, with a note and without turning red, when less than 25 GB is free, when the 1-minute load is 8 or more, or when a gate is running.
- Its report gives the commit, the duration and result of each gate, and the failing tests.
- A failure opens a P0 issue and writes a red marker on the gate machine. The merge procedure checks that marker before each merge: while it is present, nothing merges except the fix. The next green nightly removes it.

## 9. Release gates and their per-PR predictors

A pull request passes the PR check of process v5 and v6 (`ops/pr-check.sh` on the gate machine, outside this repository), not the release gates of `docs/release-gates.md`; those run on the head of `main` every night. A failure that only a release gate can see is found the next night, after the change merged. Each class of such a failure therefore needs a cheap check in the PR check that fails the pull request for the same reason: a **predictor** (#2686, part of #2684). A predictor is not the gate and is no evidence for a release; it only moves the most likely red night to the pull request.

The PR check runs `scripts/parity.sh plan` (the copy `origin/main` holds, as for `scripts/gate-tier.sh`) on the changed paths, and runs only the predictors it names. Each is path-triggered:

| Predictor | Runs when the change touches | What it runs | Cost on the gate machine |
|---|---|---|---|
| `rustdoc` (#2673) | `crates/`, `Cargo.toml`, `Cargo.lock`, `rust-toolchain*`, `.cargo/` | `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked`, the command of `scripts/local-ci.sh` | 0 to 23 s |
| `parity-miri` | `crates/una-rt/`, `scripts/sanitize.sh`, `scripts/sanitize-miri-ignored.txt`, `docs/release-gates.md` | `scripts/parity.sh counts-miri`: the `miri` mention count against the one `scripts/sanitize.sh` and `docs/release-gates.md` state; the tests that una-rt's unit tests built with `--cfg miri` ignore, against `scripts/sanitize-miri-ignored.txt`; the tests that build lists against the ordinary build's | 77 s cold (its own target directory, `target/parity-miri`), under 1 s warm, plus the una-rt test unit after a change |
| `parity-limits` | `scripts/limits.sh`, `crates/una-cli/tests/{solver_limits,release_gates}.rs`, `crates/una-sys/tests/solver_confinement.rs` | `scripts/parity.sh counts-limits`: the test of `release_gates.rs` that holds the case counts of `scripts/limits.sh` to the test files | under 1 s after the check's build |
| release-gate suites | `crates/una-rt/`, `crates/una-interp/`, `crates/una-http/`, `crates/una-sys/`, `scripts/`, `supply-chain/{tools,z3}.lock`, `.github/workflows/`, the test files `release_gates.rs` reads | the long suites `una-cli::release_gates` and `una-cli::http` join the nextest selection (lane S runs them already) | see the PR's measurement in #2686 |
| `parity-shared` | `crates/una-rt/` | `scripts/parity.sh shared-process`: una-rt's unit tests in one process, the form `cargo test -p una-rt --lib` has in the `build` and `mac` gates (nextest runs one process per test), from a fresh temporary directory, as `scripts/sanitize.sh` runs the binary from outside the package | about 160 to 180 s (measured 2026-12-06 under another check's load), set by the longest test, the FFI scenario |
| `parity-fuzz` | a crate a fuzz target names (`una-core`, `una-rt`, `una-project`, `una-syntax`, `una-link`), the target's source or seeds; every target for `fuzz/Cargo.*`, `scripts/fuzz-targets.sh`, `scripts/check-toolchain.toml` | `scripts/parity.sh fuzz T...`: the targets built as the `sanitize` gate builds them, its listing, instrumentation and canary checks, then each target for 60 s from its seeds with the gate's seed, at most 360 s in all (an equal share each, at least 10 s), against the smoke floors of `scripts/fuzz-smoke.sh` | the build (incremental in `target/fuzz-smoke`), then 60 s a target, 360 s at most |
| `deflake-bounds` (#2687) | any test function the change adds or changes | `scripts/deflake.py bounds`: fails an added upper bound on wall time in a test outside class Q (below) | seconds |
| `deflake` (#2687) | a test function the change adds or changes in the concurrency and timing areas of `scripts/deflake.txt` | `scripts/deflake.py run`: each such test 20 times, 50 in lane S, with `cargo nextest run --stress-count`, under load, time-boxed | at most 180 s |

**Deflake on entry** (#2687). Seven red nights came from tests that depend on wall time, order or a race, several of them new (#2157, #2161, #2164, #2166, #2495, #2678). A flaky test should not enter `main`, so the PR check runs two steps from `scripts/deflake.py` and its area list `scripts/deflake.txt`, both the copies `origin/main` holds:

- **Selection.** A test function is added or changed when an added or removed line of `git diff origin/main...HEAD` falls between its first attribute and its closing brace. It is in the concurrency and timing areas when its file matches a `path` rule of the list (the scheduler, tasks, timers, deadlines, the reactor and serving in each engine, `una-http`, `una-sys`, the serving, limit, clock and timing suites of `una-cli`), its name a `name` rule (whole words such as `race`, `thread`, `task`, `timeout`, `deadline`, `serve`, `cancel`, `clock`), or its body a `body` rule (`thread::spawn`, `Instant::now`, `.elapsed()`, `mpsc::`, `--workers`, ...). The list is maintained in the repository; a change to it is reviewed like any other.
- **Repetition under load.** `deflake` runs the selected tests, less those of class Q, 20 times (50 for lane S, `--full`) in one `cargo nextest run --stress-count`, beside a load generator of about the night's level: one busy loop per processor but two, and one writer that writes, syncs, reads and deletes 32 MiB in a loop. The load stops with the run, on a signal, when the script dies, and at the time box plus 30 s in any case. A failure in any repetition fails the check and names the test and the repetition (`FAIL una-http::resolve hung_lookups_... in repetition 7 of 20 under load`).
- **Time box.** The step adds at most 180 s (`PR_CHECK_DEFLAKE_BUDGET`). When the repetitions do not fit, the run stops at the box and the step reports how many completed (`12 of 20 repetitions fit`); the missing ones are not a failure. The repetition the box ends is cut and not counted: a test the box interrupted (a `SIGINT`, `SIGKILL` or `SIGTERM` after the cut, which nextest counts as failed) is not a failure, while a `FAIL` line, or more failed tests in that repetition than the box interrupted, still fails the check (#2725). Phase 1 of process v6 (the functional gates on hosted runners, #2690 to #2694) takes the rest.
- **No new wall-clock bound per PR.** ADR 0132 (rules 17 and 18) makes a deterministic count of steps the per-PR form of a time or scaling claim, and leaves time measurements to the night's quiet machine (class Q, #2558). `deflake-bounds` therefore fails an added assertion that bounds wall time from above in a test outside class Q: an `assert!` whose condition holds `x < bound`, `x <= bound`, `bound > x` or `bound >= x`, where `x` is read from `Instant::now()`, `.elapsed()`, `duration_since`, `SystemTime::now()`, `timing::timed`, a binding that holds one, or a function of the same file that reads the clock and returns a duration or a number, or is a time-named binding (`took`, `elapsed`, `spent`, `wall`, `latency`, ...) compared with a `Duration`; and an `assert_growth` given wall times. It does not fire on what only stops a hang: a lower bound (`took >= deadline`, which load cannot break), a constant bound of 30 s or more, an assertion inside a `loop` or `while` that polls to a deadline, or a guard that is not an assertion (`recv_timeout`, `if ... { panic!(...) }`). Processor time (`cpu::in_child`, `best_of_three` over it) is not wall time. A comparison of a duration that is not wall time (virtual time, a computed backoff) carries the comment `// deflake: not wall time` on the assertion. Class Q is: a `quiet` file of the list (`timing_channels.rs`, `http_limits.rs`, the crypto timing and performance suites), an `#[ignore]`d test (the night runs it with `--ignored`, ADR 0132 rule 18), and a test of an exclusive group of `.config/nextest.toml` (`threads-required = "num-cpus"`), which the PR check never runs. Only added lines count: the wall-clock bounds already on `main` (about a hundred on 2026-12-06) are not new.

`scripts/deflake-test.py` is the script's self-test (fixture repositories for each rule above, the parsing of nextest's stress output, the load's stop); `crates/una-cli/tests/release_gates.rs` runs it.

Every release gate, with its predictor or the reason it has none:

| Gate | Per-PR predictor | Why none, or what is left |
|---|---|---|
| `clone` | the PR check's tree check: `HEAD` is the checked SHA and the tree has no uncommitted or untracked source | |
| `build` | the nextest selection (the tests); `parity-shared` (una-rt in one process); `rustdoc`; `deflake` (the changed concurrency and timing tests, repeated under load) | `cargo test --workspace` in one process per binary runs only for una-rt's unit tests: the other binaries' shared-process failures stay for the night. The cold release build, the product's tier 1 check of `examples/` and the C math library check need release artifacts (minutes): none per PR |
| `deps` | `una-cli::dependencies` (the review record lists exactly the packages of `Cargo.lock` and `fuzz/Cargo.lock`), in the selection whenever a lock changes | `cargo-deny` against a fetched advisory database: an advisory published after the merge is not a property of the change |
| `mac` | fmt, clippy, the tests, `rustdoc`, doc links, the changelog fragments, as above | the released sections of `CHANGELOG.md` need the tags; the timing oracles need a quiet machine; the C math library check needs release artifacts; the formal replay and the Lean build: see `formal` |
| `linux`, `linux-arm64` | none | a container run of several minutes; not required since #3263 (Linux is not a shipped target), and rule 1 of `docs/release-gates.md` asks for no Linux run on a pull request |
| `release`, `reproducible`, `toolchain-free` | the release-gate suites (the fixtures of `scripts/release.sh`, `scripts/local-release.sh`, `scripts/check-release.sh`) | a release archive from cold, twice, takes tens of minutes |
| `determinism` | the conformance and determinism suites, in every selection | the second run and its comparison stay for the night |
| `native` | the gate-tier extras: the `interpreter::` and `linkers::` tests of each changed program | the whole equivalence test is a long suite |
| `timing-channels` | `deflake` and `deflake-bounds` for the tests a change adds or changes (not the oracles themselves) | real-clock oracles need a quiet machine (class Q of process v6) |
| `owner-replay` | none | the bounded model to depth 5 takes minutes; its counts are those of one run of the model |
| `sanitize` | `parity-miri` (the Miri lists and the mention count, without Miri); `parity-fuzz` (the targets whose crate changed); `parity-shared` (the run from outside the package) | Miri itself (undefined behavior), AddressSanitizer on una-rt's unit tests and on the native equivalence test, and the full fuzz counts and floors: tens of minutes on the checking toolchain |
| `docs` | doc links (`scripts/doc-links.py`) | the docs bundle and its neutrality pattern need the gate machine's keychain |
| `formal` | none | the Lean build takes minutes; `formal/` is a fast path and rarely changes |
| `hunt`, `hunt-linux-arm64` | none | the fixed run needs the product's `una` and the sandbox; tens of minutes |
| `solver-identity` | none | every query of the repository against two solvers, in a release build |
| `limits`, `limits-linux-arm64`, `limits-linux` | `parity-limits` (the counts); the release-gate suites (the leg and its counting) | the cases themselves run in a release build, natively on each target |
