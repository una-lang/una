# Phase timings: `--timings` and `una.timings/1`

`una check` and `una build` take `--timings <FILE>` (#3144). The flag writes the wall time of each phase of the command, and the proof cache's hits and misses, to `FILE`. It exists to measure where the time of a check or a build goes before work on a phase is chosen: by Amdahl's law, speeding up one phase helps only in proportion to its share.

The flag is normative toolchain behavior, stated in one sentence of [`spec/13 §5`](../spec/13-diagnostics-and-abi.md), the command line (v0.6, #3144): what the file holds, the key order of `una.timings/1`, that nothing else of the command's output changes, and the versioning rule. If this page and the spec disagree, the spec wins. This page is the longer description: what each phase covers, the meaning of each key, and the table. It changes nothing in the language.

## What the flag changes

Only `FILE`. The command's stdout, stderr, exit code, diagnostics and artifacts (the executable of `una build`, the proof cache) are byte for byte those of the same run without the flag. Time is not deterministic, so it never goes to stdout or stderr, whose content `compiler/architecture.md §6` keeps deterministic.

- `FILE` is written as every file the toolchain writes, through `una_diag::safe_write` (#1160): through a fresh temporary file and a rename, and never through a symbolic link, at its name or in its directory, that leads out of its root. The root is the file's own directory for an absolute path or a relative one with `..`, which only the user types, and the current directory for a plain relative path, so a link a package commits cannot send the file out of it, as for `una build --out`.
- `FILE` is first written empty, before the command starts. A file that cannot be made, or that such a link would redirect, is a usage error, exit code 2, and nothing runs: `error: cannot write the timings to `<FILE>`: <reason>` on stderr, as for `una run --trace`.
- The document is written after the command returns, for every outcome: a package that checks, one with diagnostics, a usage error after the start. A command whose own output could not be written exits as it would without the flag, and writes no document.
- A document that cannot be written is reported on stderr, last, with the line above, and the exit code is 2, or the command's when that is higher (3).
- With the global `--json` flag, `FILE` holds one `una.timings/1` document on one line. Without it, `FILE` holds a table for people.

## The phases

The phases are the ones the pipeline has as separate steps in `una-cli`, back to back, so their times add up to the work of the command. They are not finer than that: the type checker runs types, effects, capabilities, failures and information flow in the same passes over each module (`crates/una-check/src/types/mod.rs`), so those are one phase, `types`, and the encoding to SMT-LIB, the proof cache and the solver run in one call of the verifier, so they are one phase, `smt`.

| Phase | Command | What it covers |
| --- | --- | --- |
| `load` | both | Reading the package from disk: the manifest, the lock, the modules, and the path and registry dependencies. |
| `parse` | both | The manifest's settings, the floating-point probes of editions 0.3 and later, and the lexing, parsing, recovery (ADR 0096) and canonical-form check (U7001) of every module. |
| `names` | both | The locked clauses of `[contracts]` (ADR 0092), and the resolution of modules and names. |
| `types` | both | The type checker: kinds, types, effects, capabilities, failures, information flow, timing labels and the elaboration to Core IR; then the diagnostics withheld after a broken declaration (ADR 0096 rule 9) and the binding words of edition 0.5 (ADR 0137 rule 10). |
| `lock` | both | Each mounted path package against `ita.lock` (#2952). |
| `obligations` | both, tier 1 | The proof obligations generated over Core IR (`spec/12 §3`). |
| `smt` | both, tier 1 | The encoding to SMT-LIB, the lookups and stores of the proof cache, the solver children, and the obligations' diagnostics (`spec/12 §5`). |
| `codegen` | `build` | The entry, the description of the program that the executable reads at start, and the lowering of Core IR to machine code in an object (`una-codegen`). |
| `link` | `build` | The link with the runtime library, by the internal linker or `cc`, and the executable put in place. |

A phase that did not run is `null`: tier 1 does not run at `--tier 0` or when tier 0 reports a diagnostic, `smt` does not run when tier 1 generates no obligation, `una check` never runs `codegen` or `link`, and a command that stops early leaves the later phases out. The time outside every phase, `total_us` minus their sum, is the command's own: the parsing of its options, the key of the proof cache, and the writing of its output.

## `una.timings/1`

```json
{
  "schema": "una.timings/1",
  "command": "check",
  "tier": 1,
  "exit_code": 0,
  "total_us": 412337,
  "phases": {
    "load": { "wall_us": 1021 },
    "parse": { "wall_us": 9412 },
    "names": { "wall_us": 1763 },
    "types": { "wall_us": 38270 },
    "lock": { "wall_us": 4 },
    "obligations": { "wall_us": 2218 },
    "smt": { "wall_us": 357905 },
    "codegen": null,
    "link": null
  },
  "obligations": 42,
  "proof_cache": { "enabled": true, "hits": 40, "misses": 2 }
}
```

The keys are written in this order, on one line.

- `schema`: `una.timings/1`.
- `command`: `check` or `build`, a closed set.
- `tier`: the tier the command checked at, 0 or 1; `una build` always checks at tier 1.
- `exit_code`: the command's exit code (`spec/13 §5`), before any failure to write this document.
- `total_us`: the wall time of the command in microseconds, from after its arguments are parsed to its return.
- `phases`: one key per phase of the table above, every key present in every document, in that order. Each value is `{"wall_us": n}`, the phase's wall time in microseconds, or `null` when the phase did not run.
- `obligations`: the number of obligations tier 1 generated, or `null` when tier 1 did not run.
- `proof_cache`: `null` when tier 1 produced no outcome; otherwise `enabled`, whether the run used a proof cache (ADR 0064: a usable key, and no link on the way to `.una/cache/proofs`), `hits`, the obligations whose outcome came from the cache, and `misses`, the others. `hits + misses` is `obligations`. With the cache off, every obligation is a miss.

Times are whole microseconds of the monotonic clock, saturated at 2^64 - 1. They are wall time, not processor time: the solver children run in parallel, so `smt` is shorter than the processor time they use.

**Versioning (ADR 0076).** A key added to the document, a phase included, keeps the version, and consumers MUST ignore keys they do not know. Removing or renaming a key, a phase included, changing its type, or changing what it means, such as moving work from one phase to another, bumps the version. `command` is a closed set: a third command bumps the version.

## The table

Without `--json`, `FILE` holds a header, one row per phase with its wall time in milliseconds and its share of the total, `-` for a phase that did not run, then `other` (the time outside the phases) and `total`, and a last line on the obligations and the proof cache:

```text
una check timings (una.timings/1), tier 1, exit code 0
phase             wall ms   share
load                1.021    0.2%
parse               9.412    2.2%
names               1.763    0.4%
types              38.270    9.2%
lock                0.004    0.0%
obligations         2.218    0.5%
smt               357.905   86.7%
codegen                 -       -
link                    -       -
other               1.744    0.4%
total             412.337  100.0%
obligations: 42; proof cache on: 40 hits, 2 misses
```

Shares are rounded down to a tenth of a percent, so they may add up to less than 100%.

## Cost

With the flag absent, no clock is read: each hook takes an absent recorder and does nothing. With the flag, the recorder reads the monotonic clock once per phase boundary and takes an uncontended lock per phase, a few microseconds a run; the measured overhead is stated in the pull request that added it (#3144).

## Tests

`crates/una-cli/src/timings.rs` (unit tests: the phase list and its order, the document's keys, the table) and `crates/una-cli/tests/timings.rs` (the phases of `una check` at both tiers and of `una build`, the cache's misses and then hits, the cache off, the table, a file that cannot be made, and the same output and executable with and without the flag).
