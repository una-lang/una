# 0036. Exit code of project-file diagnostics

- Status: Accepted
- Date: 2026-09-29
- Deciders: Owner (accepted on 2026-09-29), on a proposal by Owner (fix request F-0001-03)

## Context

`spec/13 §5` defines the exit codes: "`0` success, `1` errors in the program or failed tests, `2` usage or configuration error, `3` internal compiler error." It does not say which of `1` and `2` a diagnostic about the project files carries.

- An invalid `una.toml` is U7002 and a missing or invalid `verification.lock` is U7004 (`spec/13 §4`, `§9`). Both are problems of configuration in the everyday sense of the word.
- Both are reported as diagnostics: they have a code, a domain (`project`), a position (`una.toml` 1:1 for a missing lock, ADR 0022) and an explain text, and they appear in `una.diagnostics/1`, and in the `diagnostics` of `una.run/1` (status `rejected`) and `una.test/1`.
- The reference compiler exits with `1` for both, as for every other diagnostic. Code `2` is used only for problems that are not diagnostics and go to stderr as plain text: an unknown flag, a path that is not a package (`spec/13 §9`), an unknown name for `una contract` or `una trace`, a bad `--grant` value, an unreadable key file.
- Agents read the exit code before the document. For them, `1` means "read the diagnostics and repair", and `2` means "the command itself was wrong; there is no document to repair from".

The review of the syntax reference guide (`docs/fixes/0001-syntax-guide-review.md`, F-0001-03) found the wording ambiguous. This ADR settles it; it does not change the compiler until it is accepted.

## Decision

Option A: **keep exit code `1`**, and make `spec/13 §5` say so. The owner accepted it with this rule:

- exit `1` means the output contains at least one error diagnostic with a code;
- exit `2` means an invocation problem with no diagnostic document.

1. Every problem reported as a diagnostic with a registered code, U7002 and U7004 included, exits with `1` (or `3` for U8001). U7002 and U7004 appear in human and `--json` output like any other diagnostic. This is the rule the compiler follows today.
2. Exit code `2` is for problems of the invocation that are not diagnostics and are printed to stderr as text, with no diagnostic document on stdout: command-line flags and their values, grants given on the command line, a path that is not a package or a file, and the names given to `una contract` and `una trace`.
3. The outcomes that `spec/13 §5`, `spec/08 §1` and ADRs 0033 and 0034 already give exit code `1` without a diagnostic keep it: an obligation that is not proven in `una obligations`, `una trace` and `una report`, and a failed example in `una test`. Whether these should also carry a diagnostic is listed under "Needs review" in `docs/fixes/0001-syntax-guide-review.md`.
4. `spec/13 §5` states the rule, and says that a problem of the project files (`una.toml`, U7002; `verification.lock`, U7004) is a diagnostic and exits with `1`.

## Consequences

- No change to the ABI. Agents keep one rule: a diagnostic code means exit `1`.
- One gap in the compiler, found while confirming rule 1 and listed for the v0.1 closure run in `docs/fixes/0001-syntax-guide-review.md`: `una contract` and `una trace` check the name they are given before the project files, so an unknown name with an invalid `una.toml` or a missing `verification.lock` exits with `2` and hides U7002 or U7004. Every other command reports them, in human and `--json` output, with exit `1`.
- The word "configuration" leaves the exit code table, so the guide and the spec cannot disagree about it again.
- A U7004 or U5003 caused by the environment (a missing lock, a solver of another version) still reads as "errors in the program" by exit code alone; the diagnostic's domain (`project`, `verification`) tells them apart.

## Alternatives considered

- **Option B: exit code `2` for U7002 and U7004.** It matches the everyday reading of "configuration error", and it lets a script tell a broken project setup from a broken program without parsing JSON. Not proposed because:
  - it changes the ABI that agents rely on after the v0.1 review, for a distinction the `domain` field already carries;
  - exit code `2` would then sometimes come with a JSON document on stdout and sometimes with none, where today it never has one;
  - `una run` and `una test` would need a second meaning of `rejected`, or a new status, since they carry these diagnostics in their documents.
- **Option C: leave the wording as it is.** Not chosen: the ambiguity is what the review found.

## Amendment (2026-11-29, Accepted): the exit codes hold once `una` or an executable runs (#1765)

- Status: Accepted by the Owner on 2026-11-29. The accepted text of this record above this amendment is unchanged; where the two differ, this amendment governs. It records in this record what PR #2444 (#1765) put in `spec/13 §5` and `spec/26 §6` rule 3.
- Issue: #1765.

**Why.** Rule 2 gives exit code `2` to every problem of the invocation that is not a diagnostic, and `spec/26 §6` rule 3 makes a soft limit of open files too small for the stop handlers such a usage error (#1757). Card #1765 asked for exit code `2` also when a process starts with every descriptor under its soft limit (`ulimit -n`) already open. That case cannot reach any code of `una` or of the runtime: `una` and every executable that `una build` links are linked against the system's shared libraries, and the system's dynamic loader needs a free descriptor to open them before `main` runs. `/bin/echo` behaves the same. No code of the project can report it, so the exit code the card wanted cannot be given.

**The change.** The exit codes of `spec/13 §5` (this record's rules 1 to 4) are those of `una` and of executables once they run.

1. **No descriptor free.** With no descriptor free under the soft limit at the start, the system's dynamic loader ends the process before any of their code runs, in either engine. On macOS, `dyld` ends it with SIGABRT and writes nothing (exit status 134 under a shell). On Linux, the loader writes `error while loading shared libraries: ... Error 24` and exits with `127`. Neither is a usage error, since neither `una` nor the runtime can report it, and neither is an exit code of this record.
2. **One descriptor free.** With one descriptor free at the start, `una` and executables run, and a run that installs the stop handlers reports the usage error of `spec/26 §6` rule 3, exit code `2`, which names the limit and the descriptors the stop handling needs.

**What does not change.** Rules 1 to 4: a diagnostic with a registered code exits with `1` (or `3` for U8001), and exit code `2` is a problem of the invocation printed to stderr with no diagnostic document. No guarantee of the language is weakened: the end in the loader is a fact of the environment before any Una code runs, and nothing of the program has run when it happens.

**Where it is stated and checked.**
- `spec/13 §5` (the exit codes) and `spec/26 §6` rule 3 (the stop handlers' limits) state both cases; `docs/guide/known-limits.md` lists the missing message.
- `crates/una-cli/tests/descriptor_limit.rs` pins both: `a_run_with_no_free_descriptor_ends_in_the_system_loader` (the loader's end, per system) and `a_run_with_one_free_descriptor_starts_or_is_a_usage_error` (the usage error of rule 3, or a start when the handlers are not installed).

**Cost.** None: no code changes.
