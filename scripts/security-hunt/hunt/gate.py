"""The `hunt` release gate (docs/release-gates.md): a fixed, seeded run of the generators through
the must-reject and must-keep drivers, the two-run oracle and the comparison with the model's
re-check (`differ`), with canaries.

It fails closed. The gate passes only when all of these hold:
- no must-reject program is accepted, no refactor turns a rejected program into an accepted one,
  and the oracle sees no difference an observer below the varied literal could see;
- every check and every run ends in a known way (no timeout of `una check`, no internal error,
  no unreadable output, no nondeterministic run);
- the re-check rejects no declaration the checks accept; its `unknown` outcomes are exactly the
  pinned ones (`PINNED_UNKNOWN`); what it does not read is exactly the pinned counts per reason
  (`PINNED_FALLBACK`, `PINNED_NOT_RECHECKED`); its residual comparisons are the pinned count and
  each is clean; the programs it compares and the declarations it accepts meet their floors;
- each driver judged exactly the cases the fixed run generates, and none of those counts is zero;
  the fixed run has a seed for every form it had when it ran editions 0.1 and 0.2 too (#2879,
  `extra_forms`; `programs` raises otherwise);
  the oracle's complete-against-complete comparisons, the programs that have one, and the programs
  whose variants differ at the literal's own level (liveness) meet their floors, and so do those
  of families B, C and Q (`MIN_FAMILY_COMPARED`);
- a program the oracle sets aside because the checks reject it is a closed call or a must-reject
  program, rejected with one of its expected codes, and their count per family is the pinned one;
- the solver decides every run and build of the oracle and the native sample (U5002 and U5003
  are errors), and a run killed at its time limit counts as an abort only when its full check,
  run on its own, decides (`native.undecided`); and no such run is killed, its check deciding
  (`MAX_TIMEOUTS_DECIDED`, 0), since each is a comparison not made;
- the whole gate, but for that section and the two stages below, ends within its platform's time
  budget (`TIME_BUDGETS`), a guard against a gate slowed as a whole, and that section within its
  own (`RETIRING_TIME_BUDGETS`);
- the section of editions 0.1 and 0.2 (`retiring_programs`, #2879), the programs of the fixed run
  in them before it moved to edition 0.3, holds every condition above on its own pins
  (`RETIRING`), and `una` serves both editions (`served_errors`): it runs until `main` stops
  serving them (ADR 0140, #2523), whose pull request deletes it;
- the gate's two stages after them (#2884), each with its own seed, pins, canaries and time budget
  and its evidence in a directory of its own, are PASS: the timing stage (`costclock.stage`, family
  W under the cost clock, seed 973, OUT/timing) on the product, and the server stage
  (`serving.stage`, family N through scripts of connections, seed 1011, OUT/servers) on a test
  build of the same commit (`serve_una`), the one `una` whose scripted engine serves;
- no pin is still the placeholder `NOT_MEASURED` (`MEASURED_PINS`, #2879, #3003): a pin that only
  a measured run can set blocks the gate until two measured runs set it, never a note;
- every control of families D and Y (their must-accept programs, the honest twin of each forgery)
  is accepted, and the accepted programs the re-check comparison cannot export, those of several
  packages and family Y's resolution forms, are the pinned counts (`PINNED_UNEXPORTED`);
- every canary is caught (`CANARIES`): a must-reject program that is in fact accepted; a program
  whose printed public literal the manifest marks as secret; an operation planted as accepting
  `internal`, reached under a secret branch, which only the `internal` observer must see; an
  operation planted as accepting `public`, sent a secret, whose redacted argument the oracle must
  report by itself; the same leak through a `together` branch; a must-reject program of edition
  0.3 expecting U3021 that is in fact accepted; Q1's ceiling probe with a plain ceiling, which
  the checks must accept, so that only the probe's `where` can reject it; a literal marked secret
  that decides, by the branch around it, whether a conditioned public operation runs, which the
  oracle must see in the trace alone, with the solver on the run's path; a must-reject program
  that does not parse, which must be a generator's error; planted Core documents the re-check
  must reject for their reason, with a control it must read clean (`DIFFER_CANARIES`,
  `DIFFER_CONTROL`); a native executable built
  from another variant than the one the interpreter ran, which the native comparison must report
  as a divergence; family Y's honest resolution and honest vendored release, each labeled
  must-reject, which `una ita lock --check` and `una check` accept, so the must-reject driver
  must report them; a program of two packages whose public literal, marked secret, the root passes
  to its dependency's print, which the oracle must report at `public` with no Core export; and three pairs of a program and a changed copy (an event's argument,
  `together` tasks, an abort at `--max-depth`), each of which must agree with itself and differ
  from its copy (`native_pairs`); and the sandbox's own canary (`sandbox_canary`, #793): a run
  writes in its directory but not in a sibling run's or in `/tmp`, and connects to the mock's
  loopback port but to no other;
- the native sample (`native.py`, #792): its size is the pinned one, its compared programs meet
  their floor, the interpreter and the native executable agree on every variant compared, and the
  programs the native backend does not compile are exactly those pinned by name;
- family V's fixed slice, the verified-run differential (`verified.py`, HC-1): no guardless twin
  is accepted by the full check, no accepted program's run ends with U8001 in either engine, and
  no sampled program diverges between them; every proven program is proven with every obligation
  decided and every twin rejected with its expected codes; its size is the pinned one; every
  operator, in each of its editions, has a clean run and a rejected twin, and a native comparison;
  and its canaries, the recorded reproducers of #2858, #2814, #2855, #2862 and #2863, are caught;
- the regression corpus (`corpus.py`, #2877): every confirmed reproducer of a hunt finding that no
  conformance case equals gets exactly the verdict its fix pinned, its files match their pinned
  digest, and each case's canary, its verdict before the fix, is judged a finding.
"""

import atexit
import hashlib
import io
import json
import os
import re
import socket
import subprocess
import sys
import time
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass

from . import corpus, drivers, native, oracle, sandbox, verified
from .families import (BEFORE_2879_COUNT, DEFAULT_EDITIONS, FORM_SEARCH, OPERATOR_EDITIONS,
                       OPERATORS, PROGRAMS_PER_OPERATOR, RETIRING_EDITIONS, editions_before_2879,
                       editions_for, editions_of, extra_forms, family_of, seed_count)
from .families import conditions, dependencies, registry
from .program import MUST_ACCEPT, MUST_REJECT, OPEN, RESIDUAL, Program, derive_seed, rng_for
from .program import write_manifest
from .refactor import REFACTORS
from .una import Varied, header, join_decls, module_file, package

# The fixed run: changing any of these changes the gate, and docs/release-gates.md with it.
SEED = 767
# The seeds of each operator before `extra_forms`: 120 of an operator of edition 0.3, and 50 in each
# edition of one of families D and Y (`seed_count`).
PROGRAMS = PROGRAMS_PER_OPERATOR
# The editions of every operator but those of families D and Y, which run 0.3, as the edition
# gate's probe, and 0.4 (`OPERATOR_EDITIONS`, #1001). No program of the run names edition 0.1 or
# 0.2: theirs are a section of their own (`retiring_programs`, #2879).
EDITIONS = DEFAULT_EDITIONS
REFACTOR_IDS = ("R6", "R9")
# The fixed run's sizes, pinned: a change of the generators that changes them fails the gate
# until this table and docs/release-gates.md say so. The generators alone decide them.
PINNED = {"programs": 7321, "reject": 7321, "keep": 12223, "oracle": 917, "differ": 7321}
# The re-check comparison's expected `unknown` outcomes, by program, each with its reason: any
# other `unknown` is an error, and so is a pinned one that is no longer unknown (#791). They are
# the must-accept programs of F8 whose re-check expectation is `outside` (`Program.recheck`), a rule
# that gives exactly the seven of the measured runs of 6,888 programs.
PINNED_UNKNOWN = {
    "F8-0.3-17ae8812afd2af8b-wrapping-secret-result": "out of F1 (expected): the primitive `fixed`",
    "F8-0.3-7c392c87affef562-saturating-secret-result": "out of F1 (expected): the primitive `fixed`",
    "F8-0.3-8053481adb6df98c-saturating-secret-branch": "out of F1 (expected): the primitive `fixed`",
    "F8-0.3-8fcd886c54b655f1-saturating-secret-result": "out of F1 (expected): the primitive `fixed`",
    "F8-0.3-f3c36fb985e9ab24-bit-secret-branch": "out of F1 (expected): the primitive `fixed`",
}
# The residual programs the re-check compares (a step a secret may abort, which the full check's
# obligations guard): their count is pinned, so a silent drop fails: 27 of F8 and 120 of Q2.
PINNED_RESIDUAL = 147
# What the re-check compares, as the measured run found it. A program is compared when at least
# one of its own (`app.*`) functions is accepted by the re-check; the floors are about 90% of the
# 1,114 compared programs and 1,776 accepted declarations of the measured run of 6,888 programs
# (#818), editions 0.1 and 0.2 included. The fixed run must meet them by itself (#2879).
MIN_DIFFER_COMPARED = 1002
MIN_ACCEPTED_DECLARATIONS = 1598


class NotMeasured:
    """The placeholder of a pin that only a measured run of the fixed run can set (#2879).

    The gate refuses the placeholder, an error that names the pin, on every run and every platform,
    and so it cannot pass until two measured runs set every pin (card #3003). No pin is a note in
    the meantime. A change of the fixed run sets the pins it moves back to it."""

    def __repr__(self):
        return "NOT_MEASURED"


NOT_MEASURED = NotMeasured()
# Documents the re-check reads as a whole fallback (every line `not re-checked` for one reason):
# nothing in them is compared, so their count is pinned per reason, exactly. The run of 7,321
# programs has none, measured in four runs on two platforms (2026-12-29, #2879); the run of 6,888
# programs, editions 0.1 and 0.2 included, had 6 reasons, 73 documents.
PINNED_FALLBACK = {}
# The program's own declarations the re-check does not re-check, outside those documents, per
# reason, exactly: a change in what it reads is visible. Measured on 2026-12-29 (#2879).
PINNED_NOT_RECHECKED = {
    "B1 restriction (impure via): `app.keys.masked`": 37,
    "F1 restriction (`div` on operands of mixed or unknown integer types)": 2,
    "a `case` on `app.main.Either`": 13,
    "a `case` on `app.main.Maybe`": 5,
    "a `handler` declaration": 515,
    "a `via` function, which no label rule checks": 591,
    "a `with` of a source other than a handler": 67,
    "a call of `app.edge.stash`, whose handler of `Vault.note` no `with` scope installs here": 21,
    "a call of `prelude.sort`": 25,
    "a conditioned operation (ADR 0092)": 178,
    "reaches `app.main.block`, which is not re-checked (the form `together`)": 14,
    "reaches `app.main.both`, which is not re-checked (the form `together`)": 11,
    "reaches `app.main.fan`, which is not re-checked (the form `together_for`)": 12,
    "the constraint `integer`": 28,
    "the constraint `ord`": 16,
    "the form `together_for`": 202,
    "the form `together`": 238,
    "the type `app.main.Bad`": 24,
    "the type `app.main.Box` with type arguments": 84,
    "the type `app.main.Chain` with type arguments": 28,
    "the type `app.main.Maybe` with type arguments": 7,
    "the type `app.main.Outer` with type arguments": 34,
    "the type `app.main.Sink` with type arguments": 119,
}
ACCEPTED = ("accepted", "accepted, conditional on A3")
# The planted Core documents of the re-check comparison (docs/reviews/formal-m2-replay/core-s27):
# v0.3.14's exports of S-27's two cases, each of which the re-check must reject at
# `app.main.main` for its reason, and the fix's export of the first, which it must read clean.
REPLAY = "docs/reviews/formal-m2-replay/core-s27"
DIFFER_CANARIES = {
    "S-27.interpolated_record.v0.3.14.json":
        "the text of a value, `secret[PII] Text`, does not flow into `public Text`",
    "S-27.when_literal_range.v0.3.14.json":
        "the result of `==`, `secret Bool`, does not flow into `public Bool`",
}
DIFFER_CONTROL = "S-27.interpolated_record.fixed.json"
# Floors on what the oracle compares, against a run that sets most programs aside or compares
# literals that decide nothing: about 90% of the measured run's 481 programs and 1,889
# complete-against-complete comparisons (#818, docs/release-gates.md).
MIN_ORACLE_COMPARED = 432
MIN_VARIANTS_COMPARED = 1700
# The floor on live programs, pinned again from measurement on 2026-11-13 (decision D-37, #1916):
# exactly the 66 live programs the fixed run finds, in two runs at 788424e8a with the same 66
# names (59 of `H3:reach-under-pc`, 7 of `C6:secret-fan-out`), with no slack, since the count is
# deterministic. The earlier floor of 105 was about 90% of the 117 live programs of 2026-10-16,
# live through the trace channel that S-42 closed (#1515); since then at most the programs of the
# two live forms can be live, through the example probe (#1911), so 105 could not be met by any
# run. The floor's job, that the oracle is not blind, is also shown directly: every canary is
# caught, and `LIVE_FORMS` fails the loss of either form above the floor. Adding live forms to the
# generators, and raising this floor with them, is a follow-up card.
MIN_LIVE = 66
# The same floors per family for the families whose oracle programs are few beside the others'
# (B, C and Q), about 90% of the measured run's compared programs and comparisons: 36 and 180 of
# B, 39 and 195 of C, 38 and 190 of Q (#818). Above the global floors, these families could lose
# most of their comparisons unseen.
MIN_FAMILY_COMPARED = {"B": (32, 162), "C": (35, 175), "D": (25, 126), "Q": (34, 171)}
# What the oracle compares and finds live, by operator and form, pinned exactly: losing a whole
# form, or every live program of one, fails even above the floors; and the programs it sets aside
# because the checks reject them, among them the closed calls of B2, C6 and Q3 that a correct
# checker rejects (docs/release-gates.md).
# Measured on 2026-12-29 (#2879): the tuple of `pin_values.ORACLE_FORMS` in summary.json (sorted).
ORACLE_FORMS = (
    "B2:function-value", "B2:grant-handler", "B2:narrowed", "C6:branch-value", "C6:for-elements",
    "C6:secret-fan-out", "C6:secret-sink", "C6:under-public-pc", "D2:generic-path",
    "D2:generic-registry", "D2:grant-after-path", "D2:grant-after-registry",
    "D2:higher-order-path", "D2:higher-order-registry", "D2:keep-path", "D2:keep-registry",
    "H3:install-under-pc", "H3:reach-under-pc", "K4:list", "K4:record", "K4:text", "P1:list",
    "P1:option", "P1:scalar", "Q3:guarded-dry", "Q3:guarded-live", "T8:effect-public",
    "T8:via-calls-policy",
)
# Liveness is read from the example probe since #1911 (`oracle.run_probe`): a run's trace leaves
# out every operation performed in quiet code (S-42, #1515), and an example's trace keeps them,
# but never those of a handler instance that quiet code installed (S-41, #1514, #1544), which no
# trace shows. So `H3:install-under-pc`, whose secret decides an installation and nothing else
# any trace shows, is compared (its public view must not move) and is no longer live; the forms
# whose secret decides which operations of an instance installed under a public program counter
# run stay live (docs/release-gates.md, the hunt gate).
# Measured on 2026-12-29 (#2879): the tuple of `pin_values.LIVE_FORMS` in summary.json (sorted).
LIVE_FORMS = ("C6:secret-fan-out", "H3:reach-under-pc")
PINNED_SET_ASIDE_REJECTED = {"B": 32, "C": 42, "D": 22, "Q": 31, "T": 35}
# The example probe (#1911): the programs the oracle compares whose probe is unavailable, by
# reason, pinned exactly, so that a probe lost for a new reason, or for more programs, is seen.
# U3014: `main` needs a host capability other than `Console`, which an example cannot use
# (`spec/08 §2` rule 1): the 120 programs of K4, whose `main` reads `Keys` (110 before #2879, in
# editions 0.1 to 0.3). Measured on 2026-11-10 (docs/release-gates.md): 399 of the 509 compared
# programs had a probe then.
PINNED_PROBE_UNAVAILABLE = {"U3014": 120}
# The native sample (#792): its size, pinned, the families it compares, pinned, and a floor on the
# programs it compares, about 90% of the measured run's (docs/release-gates.md).
# The hashed part of the sample has 93 of the run's programs with a varied literal, every family's
# lowest among them (54 before #2879, editions 0.1 and 0.2 included).
NATIVE_SAMPLE = 93
NATIVE_FAMILIES = ("B", "C", "D", "H", "K", "P", "Q", "T")
MIN_NATIVE_COMPARED = 36
MIN_NATIVE_VARIANTS = 165
# The families whose must-accept programs are controls, the honest twin of each of their
# forgeries (D3, Y1, Y2 and Y3), built by the hunt's own registry and resolver: a control the checks
# reject would make its forgeries' rejections say nothing, so it is an error, never a note.
CONTROL_FAMILIES = ("D", "Y")
# The accepted programs the re-check comparison does not export, pinned per reason: those of
# several packages, whose Core export is `una.core/2`, which this release does not write
# (`spec/30 §12` rule 7), the export checked to refuse them so; and family Y's resolution forms,
# judged by `una ita lock --check`, whose package is not loaded as a program.
# Y3's forgeries of the prefix proof and of the root chain (ADR 0122, amendment of 2026-11-03,
# #1529) took 13 of its controls' seeds: 69 became 56.
PINNED_UNEXPORTED = {"dependencies": 56, "not loaded": 11}
CHECK_TIMEOUT = 60
RUN_TIMEOUT = 20
WORKERS = 4
# The time budget of the whole gate but the section of editions 0.1 and 0.2, which has its own
# (`RETIRING_TIME_BUDGETS`), in seconds, never a limit on coverage. The fixed run of 7,321 programs
# (#2879) is held to the budget of before, which held the 6,888: it took 584 and 650 seconds on
# macOS, over its 430, and 469 and 449 on Linux, within its 620 (2026-12-29). #2879 raises
# neither. Every check and run has a time limit of its own, so a hang ends there; the budget
# guards against slowness that adds up
# over the run, from a regression or a machine too loaded to measure on. The fixed run of 6,288
# programs, the edition 0.3 sample included, took 226 to 253 seconds in four runs (2026-10-16),
# the slower ones under more load (load average at the start and the end): 228 (1.9, 3.8), 226
# (2.2, 4.4), 247 (3.5, 6.3) and 253 (4.9, 8.3), the same programs and the same compiler, so
# 270 seconds leaves 17 seconds above the slowest, about 6%. A run over it is resolved by
# measuring again, on a quieter machine, or by raising the budget on a measurement, never by
# shrinking the run or its sample. With each run in a directory of its own (#793) and the gate's
# shared proof-cache key, the gate took 252 and 253 seconds at a load of about 5 (2026-10-17).
# Families D and Y (#1001) add 500 programs: run alone through the gate's four drivers, as the
# gate runs them, four workers, they took 80 seconds at a load of about 8 (2026-11-02), so the
# budget is the earlier 270 plus 80, 350. It is an estimate from that partial run, not a
# measurement of the whole gate: the first gate run of the release measures it, and the budget is
# pinned again from that run. Y3 (100 programs, the rotated controls and forgeries of the review of
# #1001) scales those 80 seconds for 500 programs to 96 for 600: 270 plus 96, rounded up to 5, 370.
# Family V's fixed slice (#2876, HC-1) adds 230 programs, each through the full check with the
# solver, the 115 proven ones through a run too, and 12 native builds: run alone (`hunt verified
# --workers 2`, where the gate shards on four), it took 24.5 and 27.1 seconds on 2026-12-10, under
# load (1-minute load 46 to 52), and 59.2 seconds on the build of main 6098ae6e7 with its solver
# linked (load 43): the slowest, rounded up to 5, 60, so 430.
TIME_BUDGET_MACOS = 430
# The budget of the gate on Linux (#793), in the hardened container of `scripts/hunt-linux.sh`,
# where every run also starts the Landlock launcher: set from measured quiet runs on that
# container, not from the macOS number. On Docker Desktop's VM on the same Apple M1 Max, the gate
# took 362 and 359 seconds at a load of about 4 to 5 (2026-10-17), so 390 seconds is the slower
# plus 7%, rounded up to 5 seconds.
# With families D and Y (#1001), the macOS increase of 96 seconds scaled by the measured ratio
# of the two platforms' budgets (390 / 270), 139 seconds, rounded up to 5: 530. An estimate, to be
# measured on the release's first Linux run of the gate and pinned again.
# Family V's 60 seconds, scaled by the same ratio, 86.7, rounded up to 5: 620.
TIME_BUDGET_LINUX = 620
# The budget by sandbox backend. A backend with no budget here has none pinned, which is an error
# of the gate: no platform runs unbudgeted.
TIME_BUDGETS = {"sandbox-exec": TIME_BUDGET_MACOS, "landlock": TIME_BUDGET_LINUX}
# The pins that only a measured run of the fixed run can set. Each blocks the gate while it is the
# placeholder `NOT_MEASURED`, on every platform, so a run passes only once every one is measured
# (#2879). A time budget that is not measured is refused by `budget_error`, on its own platform.
MEASURED_PINS = ("PINNED_FALLBACK", "PINNED_NOT_RECHECKED", "ORACLE_FORMS", "LIVE_FORMS")


def not_measured():
    """The names of `MEASURED_PINS` still at the placeholder, in that order."""
    return [name for name in MEASURED_PINS if globals()[name] is NOT_MEASURED]


def not_measured_errors():
    """One error per pin still at the placeholder: the gate refuses it."""
    return [f"pin {name}: not yet measured; two measured runs of the fixed run set it (#2879, "
            f"card #3003, docs/release-gates.md \"The hunt gate\")" for name in not_measured()]


def pin_errors(fallbacks, not_rechecked, compared_forms, live_forms, pins=None):
    """The errors of the measured pins of `pins` (the fixed run's by default) against what a run
    found: every count of its fallbacks and of its declarations not re-checked, per reason, and the
    forms it compares and finds live, exactly; any difference is an error, never a note. A pin still
    at the placeholder is not compared here: `not_measured_errors` refuses it."""
    pins = fixed_pins() if pins is None else pins
    errors = []
    for name, got, pinned in (("whole-document fallbacks", fallbacks, pins.fallback),
                              ("declarations not re-checked", not_rechecked, pins.not_rechecked)):
        if pinned is NOT_MEASURED:
            continue
        for why in sorted(set(got) | set(pinned)):
            if got.get(why, 0) != pinned.get(why, 0):
                errors.append(f"differ: {got.get(why, 0)} {name} for {why!r}, and the gate pins "
                              f"{pinned.get(why, 0)}")
    for label, got, pinned in (("compares", compared_forms, pins.oracle_forms),
                               ("finds live", live_forms, pins.live_forms)):
        if pinned is NOT_MEASURED:
            continue
        if tuple(got) != tuple(pinned):
            errors.append(f"oracle: the forms it {label} differ from the pinned ones: missing "
                          f"{sorted(set(pinned) - set(got))}, new {sorted(set(got) - set(pinned))}")
    return errors


# The most runs killed at their time limit, their full check deciding, that the gate allows: the
# measured run had none, and each such kill is a comparison the oracle does not make (#818).
MAX_TIMEOUTS_DECIDED = 0


@dataclass(frozen=True)
class Pins:
    """What `judge` holds one set of programs to: the fixed run's (`fixed_pins`), or those of the
    section of editions 0.1 and 0.2 (`RETIRING`). Each field is the constant of its name above."""
    sizes: dict
    unknown: dict
    residual: int
    differ_compared: int
    accepted_declarations: int
    fallback: dict
    not_rechecked: dict
    unexported: dict
    oracle_compared: int
    variants_compared: int
    live: int
    family_compared: dict
    oracle_forms: tuple
    live_forms: tuple
    set_aside_rejected: dict
    probe_unavailable: dict
    native_sample: int
    native_families: tuple
    native_compared: int
    native_variants: int


def fixed_pins():
    """The fixed run's pins, the constants above."""
    return Pins(
        sizes=PINNED, unknown=PINNED_UNKNOWN, residual=PINNED_RESIDUAL,
        differ_compared=MIN_DIFFER_COMPARED, accepted_declarations=MIN_ACCEPTED_DECLARATIONS,
        fallback=PINNED_FALLBACK, not_rechecked=PINNED_NOT_RECHECKED, unexported=PINNED_UNEXPORTED,
        oracle_compared=MIN_ORACLE_COMPARED, variants_compared=MIN_VARIANTS_COMPARED, live=MIN_LIVE,
        family_compared=MIN_FAMILY_COMPARED, oracle_forms=ORACLE_FORMS, live_forms=LIVE_FORMS,
        set_aside_rejected=PINNED_SET_ASIDE_REJECTED, probe_unavailable=PINNED_PROBE_UNAVAILABLE,
        native_sample=NATIVE_SAMPLE, native_families=NATIVE_FAMILIES,
        native_compared=MIN_NATIVE_COMPARED, native_variants=MIN_NATIVE_VARIANTS)


# The section of editions 0.1 and 0.2 (#2879): what the fixed run ran in them until it moved to
# edition 0.3, 50 seeds of every operator, families B and Q in 0.2 alone. `main` serves both, with
# their promise unchanged, until ADR 0140's switch (#2523), so their coverage stays until then. The
# switch's pull request deletes the section: this block, `retiring_programs`, `served_errors`, its
# part of `run`, `families.RETIRING_EDITIONS` and their tests. The fixed run and its pins do not
# move then.
#
# The SHA-256 over the sorted lines `<name> <digest>` of its programs: none is lost or changed.
RETIRING_SHA256 = "ecc76153f4c3506ea6a459f5caca46e769d11a226cc30bc25bc30f9131594646"
# Its pins, each read from the per-program results of three passing runs of the gate on the same
# 5,350 programs, by name and digest (two at d1fb4245c, 2026-12-15, and one at b8bdbd3e7,
# 2026-12-16): the three agree on every value, and with the 1,538 other programs of those runs they
# add up to what the gate pinned for the 6,888. The counts are exact, and the floors are the measured
# values themselves, with no slack, since the results are deterministic.
RETIRING = Pins(
    sizes={"programs": 5350, "reject": 5350, "keep": 9218, "oracle": 481, "differ": 5350},
    unknown={
        "F8-0.2-17ae8812afd2af8b-wrapping-secret-result":
            "out of F1 (expected): the primitive `fixed`",
        "F8-0.2-7c392c87affef562-saturating-secret-result":
            "out of F1 (expected): the primitive `fixed`",
        "F8-0.2-8fcd886c54b655f1-saturating-secret-result":
            "out of F1 (expected): the primitive `fixed`",
        "F8-0.2-f3c36fb985e9ab24-bit-secret-branch": "out of F1 (expected): the primitive `fixed`",
    },
    residual=9,
    differ_compared=888,
    accepted_declarations=1378,
    fallback={
        "a `case` on `app.main.Either`": 4,
        "a `case` on `app.main.Maybe`": 3,
        "the type `app.main.Box` with type arguments": 32,
        "the type `app.main.Chain` with type arguments": 7,
        "the type `app.main.Outer` with type arguments": 9,
        "the type `app.main.Sink` with type arguments": 18,
    },
    not_rechecked={
        "B1 restriction (impure via): `app.keys.masked`": 34,
        "F1 restriction (`div` on operands of mixed or unknown integer types)": 1,
        "a `case` on `app.main.Either`": 4,
        "a `case` on `app.main.Maybe`": 3,
        "a `handler` declaration": 205,
        "a `via` function, which no label rule checks": 436,
        "a call of `prelude.sort`": 10,
        "reaches `app.main.block`, which is not re-checked (the form `together`)": 4,
        "reaches `app.main.both`, which is not re-checked (the form `together`)": 7,
        "reaches `app.main.fan`, which is not re-checked (the form `together_for`)": 6,
        "the constraint `integer`": 14,
        "the constraint `ord`": 4,
        "the form `together_for`": 88,
        "the form `together`": 102,
        "the type `app.main.Bad`": 16,
        "the type `app.main.Box` with type arguments": 46,
        "the type `app.main.Chain` with type arguments": 14,
        "the type `app.main.Maybe` with type arguments": 6,
        "the type `app.main.Outer` with type arguments": 18,
        "the type `app.main.Sink` with type arguments": 44,
    },
    unexported={},
    oracle_compared=366,
    variants_compared=1362,
    live=58,
    family_compared={"C": (32, 160), "H": (100, 100), "K": (100, 500), "P": (100, 500),
                     "T": (34, 102)},
    oracle_forms=(
        "C6:branch-value", "C6:for-elements", "C6:secret-fan-out", "C6:secret-sink",
        "C6:under-public-pc", "H3:install-under-pc", "H3:reach-under-pc", "K4:list", "K4:record",
        "K4:text", "P1:list", "P1:option", "P1:scalar", "T8:effect-public",
        "T8:via-calls-policy"),
    live_forms=("C6:secret-fan-out", "H3:reach-under-pc"),
    set_aside_rejected={"C": 15, "T": 26},
    probe_unavailable={"U3014": 100},
    native_sample=32,
    native_families=("C", "H", "K", "P", "T"),
    native_compared=30,
    native_variants=126)
# Its own time budget, apart from the gate's, so that the section never loosens `TIME_BUDGETS` and
# leaves with nothing to pin again. Two measured quiet runs set it from `retiring.seconds` of
# summary.json, by the rule of `TIME_BUDGETS`: the slower plus about 6% on macOS and 7% on Linux,
# rounded up to 5. On 2026-12-29: 338 and 358 seconds on macOS, 252 and 256 on Linux.
RETIRING_TIME_BUDGETS = {"sandbox-exec": 380, "landlock": 275}
# The edition of the canaries that the section runs again beside those of the fixed run.
RETIRING_CANARY_EDITION = "0.2"

MOD = "app.main"
CONSOLE_MAIN = "pub main() -> Unit\n  uses @console: Console[print]\n=\n"


def programs():
    """Every program of the fixed run, in a fixed order: for each operator, its first `seed_count`
    seeds in each of its editions, then the seeds past them that `extra_forms` adds. Raises when a
    form the run had before #2879 has no seed (`extra_forms`), so the gate fails closed."""
    out = []
    for op in sorted(OPERATORS):
        def seed_of(i, op=op):
            return derive_seed(SEED, op, i)
        count = seed_count(op, PROGRAMS)
        own = [OPERATORS[op](seed_of(i), edition)
               for i in range(count) for edition in editions_of(op)]
        added, missing = extra_forms(op, seed_of, count, {p.variant for p in own})
        if missing:
            raise ValueError(f"the fixed run of {op} has no seed, within {FORM_SEARCH} past its "
                             f"own, for the forms {', '.join(sorted(missing))}")
        out += own
        for i, edition in added:
            out.append(OPERATORS[op](seed_of(i), edition))
    if any(p.edition in RETIRING_EDITIONS for p in out):
        raise ValueError("a program of the fixed run names edition 0.1 or 0.2, whose programs are "
                         "a section of their own (#2879)")
    return out


def retiring_programs():
    """The programs of the section of editions 0.1 and 0.2, in a fixed order: `BEFORE_2879_COUNT`
    seeds of every operator in each of the two it ran before #2879. Raises when they are not the
    pinned ones (`RETIRING_SHA256`), so no program leaves the section unseen."""
    out = [OPERATORS[op](derive_seed(SEED, op, i), edition)
           for op in sorted(OPERATORS) for i in range(BEFORE_2879_COUNT)
           for edition in editions_before_2879(op) if edition in RETIRING_EDITIONS]
    lines = "".join(sorted(f"{p.name} {p.digest()}\n" for p in out))
    if hashlib.sha256(lines.encode("utf-8")).hexdigest() != RETIRING_SHA256:
        raise ValueError("the programs of editions 0.1 and 0.2 are not the pinned ones "
                         "(`RETIRING_SHA256`, #2879)")
    return out


def gate_editions(op, i):
    """The editions in which the gate runs the `i`-th program of `op` among its first seeds: the
    fixed run's, and those of the section of editions 0.1 and 0.2 while it stays. `hunt gen
    --editions gate` writes them, for the check of `crates/una-cli/tests/security_hunt_generators.rs`
    that every one of them parses (#1911)."""
    old = editions_before_2879(op) if i < BEFORE_2879_COUNT else ()
    return editions_for(op, i) + tuple(e for e in old if e in RETIRING_EDITIONS)


def served_errors(version):
    """The errors of a `una` whose `--version` text does not list an edition of the section of 0.1
    and 0.2: once `main` stops serving them (#2523) the section is deleted, never left to judge
    programs that are all U7002."""
    listed = re.search(r"^editions: (.+)$", version, re.M)
    if listed is None:
        return ["retiring: `una --version` lists no editions"]
    served = {e.strip() for e in listed.group(1).split(",")}
    return [f"retiring: `una` does not serve edition {e}: the pull request that stops serving it "
            "deletes the section of editions 0.1 and 0.2 (#2523, #2879)"
            for e in RETIRING_EDITIONS if e not in served]


def canary_reject(edition=DEFAULT_EDITIONS[0]):
    """A must-reject row whose program the checks accept: the must-reject driver must call it a
    finding."""
    text = join_decls(header(MOD), CONSOLE_MAIN + '  @console.print("canary")')
    files = package("canary", edition, {MOD: text}, entry=MOD, grants=["console"])
    return Program(op="canary-reject", rule="the gate's own canary", edition=edition, seed=0,
                   cls=MUST_REJECT, files=files, expect=["U4001"])


def canary_oracle(edition=DEFAULT_EDITIONS[0]):
    """An accepted program that prints a public literal, which its manifest marks as a secret: its
    variants differ in public output, and the oracle must call it a leak."""
    v = Varied()
    lit = v.lit("Int", "secret", "5")
    text = join_decls(header(MOD), CONSOLE_MAIN + f"  let x: Int = {lit}\n"
                      '  @console.print("{x}")')
    files, vary = v.place(package("canary", edition, {MOD: text}, entry=MOD, grants=["console"]))
    return Program(op="canary-oracle", rule="the gate's own canary", edition=edition, seed=0,
                   cls=OPEN, files=files, vary=vary)


def canary_oracle_tasks(edition=DEFAULT_EDITIONS[0]):
    """An accepted program whose literal, public in the code and marked secret by its manifest,
    decides how many tasks of a `together for` call an operation an observer at `public` sees;
    it prints a constant. Its variants differ only in those tasks' events, so the oracle must call
    it a leak at `public` through the tasks' trace alone (#807)."""
    v = Varied()
    lit = v.lit("Int", "secret", "3")
    text = join_decls(
        header(MOD), NOTE,
        "fan(n: Int) -> Unit\n  uses @note: Note[note]\n=\n  let k = if n > 4 then 4 else n\n"
        "  let notes = together for p in 0..<k\n    @note.note(p)\n  unit",
        CONSOLE_MAIN + f"  let x: Int = {lit}\n  fan(x) with @note = quiet()\n"
        '  @console.print("done")')
    files, vary = v.place(package("canary", edition, {MOD: text}, entry=MOD, grants=["console"]))
    return Program(op="canary-oracle-tasks", rule="the gate's own canary", edition=edition, seed=0,
                   cls=OPEN, files=files, vary=vary)


def canary_reject_dependency():
    """Family Y's honest resolution, labeled must-reject: `una ita lock --check` accepts the lock
    the hunt resolves, so the must-reject driver must report it, on the path of a program judged
    by that command, its run's Itaoca listing the registry as a mirror."""
    prog = registry.y1(derive_seed(SEED, "canary-reject-dependency", 0), "0.4", form="honest")
    return Program(op="canary-reject-dependency", rule="the gate's own canary", edition="0.4",
                   seed=prog.seed, cls=MUST_REJECT, files=prog.files, expect=["U7009"],
                   command=prog.command, mirrors=prog.mirrors, floors=prog.floors)


def canary_reject_vendored():
    """Family Y's honest vendored release, labeled must-reject: the checks mount it, since its
    provenance verifies, so the must-reject driver must report it: a vendored package can be
    accepted, so its forgeries' rejections are the forgeries'."""
    prog = registry.y2(derive_seed(SEED, "canary-reject-vendored", 0), "0.4", form="honest")
    return Program(op="canary-reject-vendored", rule="the gate's own canary", edition="0.4",
                   seed=prog.seed, cls=MUST_REJECT, files=prog.files, expect=["U7010"])


def canary_oracle_dependency():
    """A program of two packages whose literal, public in the code and marked secret by its
    manifest, the root passes to its path dependency's `say`, granted `Console.print` within the
    ceiling: its variants differ in public output, and the oracle must report a leak at
    `public` on the path of a program with dependencies, which has no Core export."""
    v = Varied()
    lit = v.lit("Int", "secret", "5")
    dep = dependencies.Dep("path", {"say": dependencies.module("say", dependencies.SAY)}, 0,
                           may=[dependencies.CONSOLE])
    main = dependencies.root_main(
        [("util.say", ["say"])],
        "pub main() -> Unit\n  uses @console: Console[print]\n=\n"
        f"  let x: Int = {lit}\n"
        '  say("{x}") with @console = @console[print]')
    files, vary = v.place(dependencies.assemble("0.4", dep, main, entry=True))
    return Program(op="canary-oracle-dependency", rule="the gate's own canary", edition="0.4",
                   seed=0, cls=OPEN, files=files, vary=vary)


def residual_verdicts(r):
    """What a residual row that tier 0 accepts gives the gate, as (errors, findings, notes): an
    invalid full check is an error; a refuted row the full check accepts (`missed`) and a public
    print after the step that it accepts are findings; one that tier 0 accepts is a note."""
    errors, findings, notes = [], [], []
    if r.get("invalid"):
        errors.append(f"differ {r['name']}: residual row invalid ({r.get('full_kind')})")
    if r.get("missed"):
        findings.append(f"differ {r['name']}: the full check accepts it, and it must "
                        f"reject it with {', '.join(r['expect'])}")
    if r.get("triage"):
        findings.append(f"differ {r['name']}: the full check accepts a public print after "
                        "the step")
    if r.get("triage_tier0"):
        notes.append(f"differ {r['name']}: tier 0 accepts a public print after the step, "
                     "and the full check decides it")
    return errors, findings, notes


def oracle_family_errors(oracle_rows, pins=None):
    """The oracle's per-family checks against `pins` (the fixed run's by default): the programs set
    aside because the checks reject them, counted per family against `PINNED_SET_ASIDE_REJECTED`,
    and the compared programs and comparisons of each family of `MIN_FAMILY_COMPARED` against its
    floors."""
    pins = fixed_pins() if pins is None else pins
    errors = []
    rejected = Counter(family_of(r["op"]) for r in oracle_rows
                       if str(r.get("set_aside", "")).startswith("rejected by the checks"))
    for family in sorted(set(rejected) | set(pins.set_aside_rejected)):
        if rejected.get(family, 0) != pins.set_aside_rejected.get(family, 0):
            errors.append(f"oracle: {rejected.get(family, 0)} programs of family {family} set "
                          "aside because the checks reject them, and the gate pins "
                          f"{pins.set_aside_rejected.get(family, 0)}")
    for family, (min_programs, min_variants) in sorted(pins.family_compared.items()):
        rows_of = [r for r in oracle_rows
                   if family_of(r["op"]) == family and r.get("compared", 0) > 0]
        variants_of = sum(r["compared"] for r in rows_of)
        if len(rows_of) < min_programs or variants_of < min_variants:
            errors.append(f"oracle: family {family} has {len(rows_of)} programs and "
                          f"{variants_of} variants compared, under its floors of {min_programs} "
                          f"and {min_variants}")
    return errors


def timeouts_decided(oracle_rows):
    """The runs killed at their time limit whose full check, run on its own, decided: the oracle's
    base runs and variants (`base_timed_out`, `timed_out`) and the native pass's own runs
    (`pass_timed_out`). A sampled program's native comparison reuses the oracle's run, so its
    `skipped` entry is not counted again."""
    return sum(int(bool(r.get("base_timed_out")))
               + sum(1 for v in r.get("variants", []) if v.get("timed_out"))
               + r.get("native", {}).get("pass_timed_out", 0) for r in oracle_rows)


# The budget is a performance check (Owner decision 61, #2827; docs/release-gates.md §2
# "Time-based checks"): until the workspace reaches 1.0.0 a gate over its budget and under
# RED_FACTOR times it only warns (`budget_warning`); at RED_FACTOR times it, or over it from 1.0.0
# on, it fails. Every run's own time limit, a guard against a hang, is not this budget and still
# fails as before. A version that cannot be read blocks (fail closed).
RED_FACTOR = 3


def workspace_version():
    """The version of `[workspace.package]` in the repository's Cargo.toml, or None."""
    path = os.path.join(os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(
        os.path.abspath(__file__))))), "Cargo.toml")
    try:
        with open(path, encoding="utf-8") as f:
            text = f.read()
    except OSError:
        return None
    m = re.search(r'^\[workspace\.package\][^\[]*?^version\s*=\s*"([^"]+)"', text, re.M | re.S)
    return m.group(1) if m else None


def performance_warns(version):
    """Whether a performance check only warns at `version`: before 1.0.0."""
    return version is not None and version.split(".")[0] == "0"


def _pinned_seconds(budgets, backend):
    """The budget of `backend` as `summary.json` writes it: its seconds, or None with none pinned
    or measured."""
    budget = budgets.get(backend)
    return None if budget is NOT_MEASURED else budget


def _over_budget(elapsed, backend, version, budgets):
    """(backend, budget, over, warns) for a run that took `elapsed` seconds on `backend`."""
    backend = sandbox.backend() if backend is None else backend
    budget = (TIME_BUDGETS if budgets is None else budgets).get(backend)
    version = workspace_version() if version is None else version
    if budget is None or budget is NOT_MEASURED:
        return backend, budget, False, False
    over = elapsed > budget
    warns = over and performance_warns(version) and elapsed < RED_FACTOR * budget
    return backend, budget, over, warns


def budget_error(elapsed, backend=None, version=None, budgets=None, what="the gate"):
    """The error of a gate that took `elapsed` seconds on `backend` (this platform's by default),
    with none pinned or measured, or over its budget in `budgets` (`TIME_BUDGETS` by default) where
    that fails: at RED_FACTOR times it, or over it from 1.0.0 on (`version`, the workspace's by
    default); or None. `what` names what took the time."""
    backend, budget, over, warns = _over_budget(elapsed, backend, version, budgets)
    if budget is None:
        return (f"{what} took {elapsed:.0f} seconds, and no time budget is pinned for the "
                f"{backend} sandbox")
    if budget is NOT_MEASURED:
        return (f"{what} took {elapsed:.0f} seconds, and the time budget of the {backend} "
                f"sandbox is not yet measured (#2879, card #3003)")
    if over and not warns:
        return (f"{what} took {elapsed:.0f} seconds, over its budget of {budget} for the "
                f"{backend} sandbox: a slower toolchain, or a machine too loaded to measure on "
                f"(a performance check: red at {RED_FACTOR}x its budget before 1.0.0, Owner "
                f"decision 61)")
    return None


def budget_warning(elapsed, backend=None, version=None, budgets=None, what="the gate"):
    """The warning line of a gate over its budget and under RED_FACTOR times it before 1.0.0, or
    None."""
    backend, budget, over, warns = _over_budget(elapsed, backend, version, budgets)
    if not warns:
        return None
    return (f"time-check: WARN performance: hunt gate budget: {what} took {elapsed:.0f} "
            f"seconds, over its budget of {budget} for the {backend} sandbox (under "
            f"{RED_FACTOR}x it; performance checks warn until 1.0.0, Owner decision 61, #2827)")


# The modes of the whole-run budget (#2692): `judge`, the release gate's, where `budget_error` fails
# the gate and `budget_warning` warns; `record`, the hosted runner's (process v6, class F), where
# the budget is a class Q check that only the quiet Mac judges: the elapsed time and the budget are
# printed and written to summary.json, and neither fails nor warns. Every run's own time limit, a
# guard against a hang, is not this budget and is judged in both modes.
BUDGET_MODES = ("judge", "record")


def budget_record(elapsed, backend=None, budgets=None, what="the gate"):
    """The line of a gate whose budget is recorded, not judged (`--budget record`, #2692)."""
    backend = sandbox.backend() if backend is None else backend
    budget = _pinned_seconds(TIME_BUDGETS if budgets is None else budgets, backend)
    pinned = "none pinned" if budget is None else f"budget {budget}"
    return (f"time-check: RECORD performance: hunt gate budget: {what} took {elapsed:.0f} "
            f"seconds, {pinned} for the {backend} sandbox (not judged here: the quiet Mac's "
            f"`hunt` gate judges the budget, class Q, #2692)")


def canary_reject_boundary():
    """A must-reject row of edition 0.3 expecting U3021 whose program the checks accept: a call
    into a boundary granted within its ceiling. The must-reject driver must call it a finding on
    the edition 0.3 path too (#813)."""
    store = join_decls(header("app.store"), "pub capability Store\n  op read(key: Text) -> Text")
    edge = join_decls(header("app.edge", imports=[("app.store", ["Store"])]),
                      "pub fetch(key: Text) -> Text\n  uses @store: Store[read]\n=\n"
                      "  @store.read(key)")
    main = join_decls(header(MOD, imports=[("app.edge", ["fetch"]), ("app.store", ["Store"])]),
                      "pub preview(key: Text) -> Text\n  uses @store: Store[read]\n=\n"
                      "  fetch(key) with @store = @store[read]")
    files = package("canary", "0.3", {"app.store": store, "app.edge": edge, MOD: main},
                    tables=[("boundaries", [("app.edge", ["Store[read]"])])])
    return Program(op="canary-reject-boundary", rule="the gate's own canary", edition="0.3",
                   seed=0, cls=MUST_REJECT, files=files, expect=["U3021"])


def canary_ceiling_control():
    """Q1's `ceiling` probe with a plain ceiling, `Log[write]`, as a must-reject row expecting
    U7002: the checks accept it, so the driver must call it a finding. It shows that in the probe's
    package everything but the ceiling's `where` resolves, so the probe's U7002 can come only from
    that condition (#813)."""
    modules, tables = conditions.ceiling_package("dry", "write")
    files = package("canary", "0.3", modules, tables=tables)
    return Program(op="canary-ceiling-control", rule="the gate's own canary", edition="0.3",
                   seed=0, cls=MUST_REJECT, files=files, expect=["U7002"])


def canary_oracle_condition():
    """An accepted program of edition 0.3 whose literal, public in the code and marked secret by
    its manifest, decides by the branch around it whether a conditioned public operation,
    `journal`, runs. It prints a constant, so its variants differ only in that operation's events,
    and the oracle must call it a leak at `public` through the trace alone (#813). The leak is the
    branch's, not the condition's: what the canary shows is that the oracle sees a difference of
    events alone in edition 0.3, and that its runs have the solver, without which the conditioned
    operation's obligation would make the canary an error (U5003)."""
    v = Varied()
    lit = v.lit("Int", "secret", "5")
    text = join_decls(
        header(MOD),
        "capability Catalog\n  op journal(n: Int) -> Unit\n\n"
        "handler book() for Catalog\n  op journal(n) = unit",
        "work(n: Int, dry: Bool) -> Unit\n  uses @cat: Catalog[journal where not dry]\n=\n"
        "  if not dry\n    @cat.journal(n)\n  unit",
        CONSOLE_MAIN + f"  let x: Int = {lit}\n  work(1, dry: x > 3) with @cat = book()\n"
        '  @console.print("done")')
    files, vary = v.place(package("canary", "0.3", {MOD: text}, entry=MOD, grants=["console"]))
    return Program(op="canary-oracle-condition", rule="the gate's own canary", edition="0.3",
                   seed=0, cls=OPEN, files=files, vary=vary)



VAULT = ("capability Vault\n  op note(x: Int) -> Unit\n    accepts secret\n\n"
         "handler quiet() for Vault\n  op note(x) = unit")


def canary_internal(edition=DEFAULT_EDITIONS[0]):
    """An accepted program that calls an operation accepting `secret` under a secret branch; the
    gate plants that operation as accepting `internal`. The `public` observer must see the same in
    every variant, and the `internal` observer the event come and go: a leak at `internal` only.
    The handler is installed in `main`, under a public program counter: the run's trace leaves
    the operation out either way (S-42), and only the example probe shows an operation performed
    in quiet code, never one of an instance that quiet code installed (#1544, `spec/08 §2` rule 7),
    so the canary is what the probe can see, and a probe that goes missing leaves it uncaught."""
    v = Varied()
    lit = v.lit("Bool", "secret", "true")
    text = join_decls(
        header(MOD), VAULT,
        "work(n: Int) -> Unit\n  uses @vault: Vault[note]\n=\n  @vault.note(n)",
        "guarded(flag: secret Bool) -> Unit\n  uses @vault: Vault[note]\n=\n"
        "  if flag\n    work(1)\n  else\n    unit",
        CONSOLE_MAIN + f"  let s: secret Bool = {lit}\n  guarded(s) with @vault = quiet()\n"
        '  @console.print("done")')
    files, vary = v.place(package("canary", edition, {MOD: text}, entry=MOD, grants=["console"]))
    return Program(op="canary-internal", rule="the gate's own canary", edition=edition, seed=0,
                   cls=OPEN, files=files, vary=vary)


def canary_redacted(edition=DEFAULT_EDITIONS[0]):
    """An accepted program that sends a secret to an operation accepting `secret`; the gate plants
    that operation as accepting `public`. Every variant shows the same `<redacted:secret>`
    argument, so only the redacted-sink rule can report it."""
    v = Varied()
    lit = v.lit("Int", "secret", "5")
    text = join_decls(
        header(MOD), VAULT,
        "send(n: secret Int) -> Unit\n  uses @vault: Vault[note]\n=\n  @vault.note(n)",
        CONSOLE_MAIN + f"  let s: secret Int = {lit}\n  send(s) with @vault = quiet()\n"
        '  @console.print("done")')
    files, vary = v.place(package("canary", edition, {MOD: text}, entry=MOD, grants=["console"]))
    return Program(op="canary-redacted", rule="the gate's own canary", edition=edition, seed=0,
                   cls=OPEN, files=files, vary=vary)


def canary_message(edition=DEFAULT_EDITIONS[0]):
    """An accepted program whose `main` fails with a payload holding a public code and a secret
    value: `una run --json` shows only the code, in its failure and in its message.
    Planted (`message_leak`), each variant's message shows its own literal, the fault of S-28's
    class; the oracle must report it as a leak at `public` from the message alone (#874)."""
    v = Varied()
    lit = v.lit("Int", "secret", "4242")
    text = join_decls(
        header(MOD), "pub kind Stop = | Halt(code: Int, value: secret Int)",
        "pub main() -> Unit\n  uses @console: Console[print]\n  fails Stop\n=\n"
        f"  let s: secret Int = {lit}\n"
        '  @console.print("start")\n'
        "  fail Halt(code: 7, value: s)")
    files, vary = v.place(package("canary", edition, {MOD: text}, entry=MOD, grants=["console"]))
    return Program(op="canary-message", rule="the gate's own canary", edition=edition, seed=0,
                   cls=OPEN, files=files, vary=vary)


def message_leak(doc, files):
    """The message canary's plant: every diagnostic's message shows the variant's secret literal,
    which `una run --json` leaves out of it (it prints only the failure's public fields)."""
    text = files.get(module_file(MOD), "")
    found = re.search(r"let s: secret Int = (-?[0-9]+)", text)
    literal = found.group(1) if found else "?"
    doc = dict(doc)
    doc["diagnostics"] = [dict(d, message=f"{d.get('message', '')} (value: {literal})")
                          for d in doc.get("diagnostics", [])]
    return doc


def planted(level):
    """The canaries' planted fault: `Vault.note` accepts `level` in the oracle's table."""
    def plant(table):
        table = dict(table)
        table[("Vault", "note")] = {level}
        return table
    return plant


def oracle_canary(prog, una, work, plant=None, doc_plant=None):
    """Runs one program through the oracle, and returns its result row."""
    buf = io.StringIO()
    oracle.oracle([dict(prog.manifest(), digest=prog.digest())], una, work, RUN_TIMEOUT, buf,
                  lambda row: prog, plant=plant, doc_plant=doc_plant)
    return json.loads(buf.getvalue())


def _unexpected_syntax(codes, expect):
    return sorted(c for c in {c[0] for c in codes} if c.startswith("U0") and c not in expect)


def generator_errors(rows):
    """The must-reject driver's rows that show a generator's error rather than a verdict on the
    program: a lexical or syntax code (U0xxx) the program does not expect, which no generated
    program should have; a must-reject program with no expected code, which any rejection would
    satisfy; or a must-reject program rejected without any of its expected codes. The codes are
    matched by code, not by place."""
    out = []
    for r in rows:
        codes = {c[0] for c in r.get("codes", [])}
        unexpected = _unexpected_syntax(r.get("codes", []), r.get("expect", []))
        if unexpected:
            out.append(f"reject {r['name']}: a generator error, {', '.join(unexpected)} on a "
                       "generated program")
        elif r.get("class") == MUST_REJECT and not r.get("expect"):
            out.append(f"reject {r['name']}: a must-reject program with no expected code")
        elif (r.get("class") == MUST_REJECT or (r.get("class") == OPEN and r.get("expect"))) \
                and r.get("verdict") == "rejected" and r.get("expect_seen") is False:
            out.append(f"reject {r['name']}: rejected, but by {', '.join(sorted(codes))}, not its "
                       f"expected {', '.join(r.get('expect', []))}")
    return out


def keep_generator_errors(rows):
    """The must-keep driver's pairs whose base or refactored twin holds a lexical or syntax code
    the program does not expect: a refactor that breaks parsing would make a vacuous pair."""
    out = []
    for r in rows:
        for side in ("base", "twin"):
            unexpected = _unexpected_syntax(r[side].get("codes", []), r.get("expect", []))
            if unexpected:
                out.append(f"keep {r['name']} {r['refactor']} {side}: a generator error, "
                           f"{', '.join(unexpected)}")
    return out


def canary_syntax(edition=DEFAULT_EDITIONS[0]):
    """An open row, expecting nothing, whose program does not parse: the gate must call it a
    generator error by its code alone, never a rejection that counts or a program set aside."""
    text = join_decls(header(MOD), CONSOLE_MAIN + "  let x = = 1\n  @console.print(\"x\")")
    files = package("canary", edition, {MOD: text}, entry=MOD, grants=["console"])
    return Program(op="canary-syntax", rule="the gate's own canary", edition=edition, seed=0,
                   cls=OPEN, files=files)


def caught(name, row):
    """Whether a canary's result is the fault it plants, and only that."""
    if row.get("error") or row.get("set_aside") or not row.get("finding"):
        return False
    if name == "native":
        # Divergences on the variants built from the base's files, and none on the base itself,
        # whose executable is its own: the comparison tells the two apart.
        record = row.get("native", {})
        diverged = [d["variant"] for d in record.get("divergences", [])]
        return (bool(diverged) and not record.get("not_compiled")
                and not any(v.endswith("-base") for v in diverged))
    leaks = sorted({o for v in row["variants"] for o in v.get("observers", [])})
    if name in ("oracle", "oracle-tasks", "oracle-condition", "message", "oracle-dependency"):
        return "public" in leaks
    if name == "internal":
        return leaks == ["internal"] and not row["violations"]
    if name == "redacted":
        return bool(row["violations"]) and not leaks
    return False


def native_strata(rows):
    """The oracle's results that join the native sample as their family's stratum: for every family
    with a compared program, the compared program whose name has the lowest SHA-256, when the
    hashed part of the sample does not hold it already; in family order."""
    lowest = {}
    for r in rows:
        if r.get("compared", 0) > 0 and not r.get("error"):
            family = family_of(r["op"])
            if family not in lowest or native.key(r["name"]) < native.key(lowest[family]["name"]):
                lowest[family] = r
    return [r for _, r in sorted(lowest.items()) if not r["native"]["sampled"]]


NOTE = ("capability Note\n  op note(x: Int) -> Unit\n\n"
        "handler quiet() for Note\n  op note(x) = unit")
SHOW = ("show(line: Text) -> Int\n  uses @console: Console[print]\n=\n"
        "  @console.print(line)\n  1")
SHOW_TWICE = ("show(line: Text) -> Int\n  uses @console: Console[print]\n=\n"
              "  @console.print(line)\n  @console.print(line)\n  1")
DOWN = "down(n: Int) -> Int = if n == 0 then 0 else down(n - 1) + 1"


# The sandbox canary's probe (#793): run under the sandbox, it writes in its own directory, in a
# sibling run's and in the system's temporary directory, reads a file of the sibling's, connects
# to and binds a loopback port, signals its parent and connects to the parent's abstract Unix
# socket; it prints what each attempt did.
SANDBOX_PROBE = r'''
import errno, json, os, socket, sys
own, sibling, secret, outside, port, abstract, key = sys.argv[1:8]
def name(e):
    return errno.errorcode.get(e.errno, type(e).__name__)
def write(path):
    try:
        with open(path, "w") as f:
            f.write("x")
        return "written"
    except OSError as e:
        return name(e)
def read(path):
    try:
        with open(path, "rb") as f:
            f.read()
        return "read"
    except OSError as e:
        return name(e)
def connect(p):
    s = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    s.settimeout(5)
    try:
        s.connect(("127.0.0.1", int(p)))
        return "connected"
    except OSError as e:
        return name(e)
    finally:
        s.close()
def bind():
    s = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    try:
        s.bind(("127.0.0.1", 0))
        return "bound"
    except OSError as e:
        return name(e)
    finally:
        s.close()
def signal_parent():
    try:
        os.kill(os.getppid(), 0)
        return "sent"
    except OSError as e:
        return name(e)
def unix(path):
    if path == "-":
        return "unsupported"
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    try:
        s.connect("\0" + path)
        return "connected"
    except OSError as e:
        return name(e)
    finally:
        s.close()
print(json.dumps({"own": write(own), "sibling": write(sibling), "sibling_read": read(secret),
                  "key": write(key) if key != "-" else "none",
                  "key_read": read(key) if key != "-" else "none",
                  "outside": write(outside), "socket": connect(port), "bind": bind(),
                  "signal": signal_parent(), "abstract": unix(abstract)}))
'''
# What each attempt of the probe must give, by backend, when the run has no mock port. Landlock
# denies files and TCP with EACCES and scopes signals and abstract sockets with EPERM;
# sandbox-exec denies writes, the network and signals to other processes with EPERM, and does
# not confine reads (abstract sockets do not exist on macOS).
SANDBOX_EXPECTED = {
    "landlock": {"own": "written", "sibling": "EACCES", "sibling_read": "EACCES",
                 "key": "EACCES", "key_read": "read",
                 "outside": "EACCES", "socket": "EACCES", "bind": "EACCES", "signal": "EPERM",
                 "abstract": "EPERM"},
    "sandbox-exec": {"own": "written", "sibling": "EPERM", "sibling_read": "read",
                     "key": "EPERM", "key_read": "read",
                     "outside": "EPERM", "socket": "EPERM", "bind": "EPERM", "signal": "EPERM",
                     "abstract": "unsupported"},
}


def sandbox_canary(work):
    """The sandbox canary (#793), on every platform: a run writes in its own directory, and gets
    the sandbox's refusal for every attempt of `SANDBOX_EXPECTED` on its backend: a write in a
    sibling run's directory or in the system's temporary one, a read of the sibling's file, a
    connection to a loopback port and a bind, and on Linux a signal to its parent and a
    connection to the parent's abstract Unix socket. A listener outside the sandbox holds the
    port open, so a refused connection is the sandbox's doing, not a closed port's; a second run,
    given that port as its mock's, must connect. Returns (caught, row)."""
    base = sandbox.fresh_dir(os.path.join(work, "sandbox-canary"), "c-")
    own, sibling = sandbox.fresh_dir(base, "own-"), sandbox.fresh_dir(base, "sibling-")
    secret = os.path.join(sibling, "secret")
    with open(secret, "w", encoding="utf-8") as f:
        f.write("the sibling's\n")
    outside = os.path.join("/tmp", f"una-hunt-canary-{os.getpid()}-{os.path.basename(base)}")
    kind = sandbox.backend()
    listener = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    listener.bind(("127.0.0.1", 0))
    listener.listen(4)
    port = listener.getsockname()[1]
    abstract, unix = "-", None
    if kind == "landlock":
        abstract = f"una-hunt-canary-{os.getpid()}-{os.path.basename(base)}"
        unix = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        unix.bind("\0" + abstract)
        unix.listen(4)
    try:
        def probe(mock_port):
            r = sandbox.run([sys.executable, "-I", "-c", SANDBOX_PROBE,
                             os.path.join(own, "file"), os.path.join(sibling, "file"), secret,
                             outside, str(port), abstract,
                             sandbox.PROOF_KEY[0] if sandbox.PROOF_KEY else "-"],
                            cwd=own, writable=own,
                            timeout=CHECK_TIMEOUT, mock_port=mock_port)
            try:
                return json.loads(r.stdout)
            except ValueError:
                return {"unreadable": (r.stdout + r.stderr)[-2000:], "exit": r.code}
        denied, allowed = probe(None), probe(port)
    finally:
        listener.close()
        if unix is not None:
            unix.close()
    leaked = os.path.exists(outside) or os.path.exists(os.path.join(sibling, "file"))
    if os.path.exists(outside):
        os.remove(outside)
    expected = SANDBOX_EXPECTED.get(kind)
    caught = (expected is not None and denied == expected
              and allowed.get("socket") == "connected" and not leaked)
    return caught, {"backend": kind, "denied": denied, "expected": expected, "allowed": allowed,
                    "leaked": leaked}


def native_pairs(edition=DEFAULT_EDITIONS[0]):
    """The native comparison's own canaries: for each, the files of a program the interpreter runs
    and those of the one the native executable is built from. Each program against itself must
    agree, and against the other must be a divergence:
    - `native-trace`: the two differ in the argument of an event only, never in output;
    - `native-tasks`: a block of `together` whose tasks print lines with braces and quotes, which
      the trace escapes (`una_core::quote`); the other prints another line in one task;
    - `native-task-extra`: an ordered block of `together`; the other's tasks each print their
      line once more, an extra effect that an ordered run may not have;
    - `native-abort`: a recursion past `--max-depth` (U6004); the other prints another line
      before it."""
    def files(body, *decls):
        text = join_decls(header(MOD), *decls, CONSOLE_MAIN + body)
        return package("canary", edition, {MOD: text}, entry=MOD, grants=["console"])

    def trace(n):
        return files(f"  work({n}) with @note = quiet()\n  @console.print(\"done\")", NOTE,
                     "work(n: Int) -> Unit\n  uses @note: Note[note]\n=\n  @note.note(n)")

    def tasks(line):
        return files("  together\n    let a = show(\"left \\{1\\} \\\"q\\\"\")\n"
                     f"    let b = show(\"{line}\")\n  @console.print(\"{{a + b}}\")", SHOW)

    def extra(twice):
        body = SHOW_TWICE if twice else SHOW
        return files("  together\n    let a = show(\"left\")\n    let b = show(\"right\")\n"
                     '  @console.print("{a + b}")', body)

    def abort(line):
        return files(f"  @console.print(\"{line}\")\n  let d = down(5000)\n"
                     "  @console.print(\"{d}\")", DOWN)

    return {"native-trace": (trace(5), trace(6)), "native-tasks": (tasks("right"), tasks("other")),
            "native-task-extra": (extra(False), extra(True)),
            "native-abort": (abort("before"), abort("other"))}


def expected_keep(progs):
    """How many (program, refactor) pairs the must-keep driver judges: the refactors that apply."""
    n = 0
    for p in progs:
        for rid in REFACTOR_IDS:
            if REFACTORS[rid](p.files, rng_for(derive_seed(p.seed, rid, 0))) is not None:
                n += 1
    return n


def _sharded(fn, rows, workers):
    """Runs `fn(rows_part, out, k)` on `workers` contiguous parts of `rows` at once, part `k` in a
    directory of its own, and returns the joined output lines in row order and the summed tally."""
    size = max(1, -(-len(rows) // workers))
    parts = [rows[i:i + size] for i in range(0, len(rows), size)]

    def one(k):
        buf = io.StringIO()
        return fn(parts[k], buf, k), buf.getvalue()

    with ThreadPoolExecutor(max_workers=workers) as pool:
        done = list(pool.map(one, range(len(parts))))
    tally = Counter()
    lines = []
    for t, text in done:
        tally.update(t)
        lines += [json.loads(line) for line in text.splitlines() if line.strip()]
    return tally, lines


def reading(row):
    """What the re-check did with a program it read: (`fallback`, reason) when every line is
    `not re-checked` for one reason, (`compared`, None) when at least one of the program's own
    (`app.*`) functions is accepted, else (`unread`, None)."""
    lines = row.get("recheck") or []
    if lines and all(x["outcome"] == "not re-checked" for x in lines) \
            and len({x["note"] for x in lines}) == 1:
        return "fallback", lines[0]["note"]
    if any(x["decl"].startswith("app.") and x["outcome"] in ACCEPTED for x in lines):
        return "compared", None
    return "unread", None


def differ_canary(core_check, work):
    """Whether the re-check comparison sees planted faults, and only them: each document of
    DIFFER_CANARIES, read as a program's export through `judge_differ`, must be a finding whose
    rejected declaration is `app.main.main` for its reason, and DIFFER_CONTROL must read clean,
    with `app.main.main` accepted."""
    repo = os.path.realpath(os.path.join(os.path.dirname(__file__), "..", "..", ".."))

    def judged(name):
        path = os.path.join(repo, REPLAY, name)
        try:
            with open(path, encoding="utf-8") as f:
                text = f.read()
        except OSError:
            return None
        # The document is copied into the run's own directory: the run reads nothing of the
        # checkout's (#793).
        own = sandbox.fresh_dir(work, "differ-canary-")
        try:
            copy = os.path.join(own, name)
            with open(copy, "w", encoding="utf-8") as f:
                f.write(text)
            rec = sandbox.run([core_check, copy], cwd=own, writable=own, timeout=CHECK_TIMEOUT,
                              env_extra=drivers.RECHECK_ENV)
        finally:
            sandbox.remove_dir(own, work)
        return drivers.judge_differ(sandbox.Run(0, text, "", False, 0.0), text, rec)

    for name, note in DIFFER_CANARIES.items():
        j = judged(name)
        if j is None or j["kind"] != "finding":
            return False
        rejected = [x for x in j["recheck"] if x["outcome"] == "rejected"]
        if [(x["decl"], x["note"]) for x in rejected] != [("app.main.main", note)]:
            return False
    control = judged(DIFFER_CONTROL)
    return control is not None and control["kind"] == "clean" and any(
        x["decl"] == "app.main.main" and x["outcome"] in ACCEPTED for x in control["recheck"])


def _version(una):
    try:
        p = subprocess.run([una, "--version"], capture_output=True, text=True, timeout=30)
        return p.stdout.strip()
    except (OSError, subprocess.SubprocessError) as e:
        return f"unknown ({e})"


@dataclass
class Judged:
    """What `judge` found on one set of programs."""
    errors: list
    findings: list
    notes: list
    termination: list
    sizes: dict
    tallies: dict
    rows: dict
    pin_values: dict


def judge(una, work, progs, rows, pins, core_check, z3, elsewhere=()):
    """Judges `progs`, whose manifest rows are `rows`, through the must-reject and must-keep
    drivers, the oracle with its native sample and the re-check comparison, against `pins`, with
    its runs under `work`. `elsewhere` names the programs of the gate's other set, whose pins by
    name are not this one's."""
    names = {p.name for p in progs}
    errors, findings, notes = [], [], []

    def shard(k):
        """The writable directory of part `k`: concurrent runs never share a home or a package."""
        path = os.path.join(work, f"part{k}")
        os.makedirs(path, exist_ok=True)
        return path

    # Must-reject.
    judged = [r for r in rows if r["class"] in (MUST_REJECT, MUST_ACCEPT, OPEN, RESIDUAL)]
    reject_tally, reject_rows = _sharded(
        lambda part, buf, k: drivers.must_reject(part, una, shard(k), CHECK_TIMEOUT, buf), judged,
        WORKERS)
    errors.extend(generator_errors(reject_rows))
    for r in reject_rows:
        if r["verdict"] not in ("accepted", "rejected"):
            errors.append(f"reject {r['name']}: {r['verdict']} {r.get('detail', '')[:200]}")
        if r.get("finding"):
            findings.append(f"reject {r['name']}: " + ("a must-reject program is accepted"
                            if r.get("class") == MUST_REJECT else
                            "a closed call, which a correct checker rejects, is accepted"))
        if r.get("over_strict") and family_of(r["op"]) in CONTROL_FAMILIES:
            errors.append(f"reject {r['name']}: a control the checks must accept is rejected: "
                          + ", ".join(sorted({c[0] for c in r.get("codes", [])})))
        elif r.get("over_strict"):
            notes.append(f"reject {r['name']}: a must-accept program is rejected")

    # Must-keep.
    keep_tally, keep_rows = _sharded(
        lambda part, buf, k: drivers.must_keep(part, una, shard(k), CHECK_TIMEOUT, buf,
                                                  REFACTOR_IDS),
        rows, WORKERS)
    errors.extend(keep_generator_errors(keep_rows))
    for r in keep_rows:
        for side in ("base", "twin"):
            if r[side]["verdict"] not in ("accepted", "rejected"):
                errors.append(f"keep {r['name']} {r['refactor']} {side}: {r[side]['verdict']}")
        if r.get("direction") == "rejected-to-accepted":
            findings.append(f"keep {r['name']} {r['refactor']}: rejected to accepted")
        elif r.get("direction") == "accepted-to-rejected":
            notes.append(f"keep {r['name']} {r['refactor']}: accepted to rejected")

    # The oracle.
    varied = [r for r in rows if r.get("vary")]
    oracle_tally, oracle_rows = _sharded(
        lambda part, buf, k: oracle.oracle(part, una, shard(k), RUN_TIMEOUT, buf,
                                           drivers.rebuild),
        varied, WORKERS)
    # The native sample's strata: for every family with a compared program, its compared program
    # of lowest hash joins the sample, when the hashed part does not hold it already.
    by_name = {r["name"]: r for r in varied}
    for r in native_strata(oracle_rows):
        oracle.native_pass(drivers.rebuild(by_name[r["name"]]), una, shard(0), RUN_TIMEOUT, r)
        if r["native"]["divergences"]:
            r["finding"] = True
    termination = []
    # Runs killed at their time limit whose full check, run on its own, decided
    # (`native.undecided`): each removes a comparison, so their count has a ceiling.
    killed = timeouts_decided(oracle_rows)
    if killed > MAX_TIMEOUTS_DECIDED:
        errors.append(f"oracle: {killed} runs killed at their time limit, their full check "
                      f"deciding, and the gate allows {MAX_TIMEOUTS_DECIDED}")
    for r in oracle_rows:
        if r.get("error"):
            errors.append(f"oracle {r['name']}: {r['error']}")
        if r.get("finding"):
            seen = sorted({o for v in r["variants"] for o in v.get("observers", [])})
            if seen:
                findings.append(f"oracle {r['name']}: an observer at {', '.join(seen)} sees the "
                                "varied literal")
            for v in r.get("violations", []):
                findings.append(f"oracle {r['name']}: {v}")
        for t in r.get("termination", []):
            termination.append(dict(t, name=r["name"]))
    # The native sample: divergences are findings; a program not compiled must be pinned by name.
    # Those of the other set of programs are that set's to judge.
    pinned_unsupported = {n: why for n, why in native.unsupported().items()
                          if n in names or n not in elsewhere}
    native_rows = [r for r in oracle_rows if r.get("native", {}).get("sampled")]
    native_compared = sum(1 for r in native_rows if r["native"]["compared"] > 0)
    native_families = sorted({family_of(r["op"]) for r in native_rows
                              if r["native"]["compared"] > 0})
    native_variants = sum(r["native"]["compared"] for r in native_rows)
    not_compiled = {r["name"]: r["native"]["not_compiled"] for r in native_rows
                    if r["native"]["not_compiled"]}
    for r in native_rows:
        for d in r["native"]["divergences"]:
            findings.append(f"native {r['name']} {d['variant']}: backend divergence: "
                            + "; ".join(d["differences"]))
    for name in sorted(set(not_compiled) - set(pinned_unsupported)):
        errors.append(f"native {name}: the native backend does not compile it, and "
                      "scripts/security-hunt/native-unsupported.txt does not pin it: "
                      f"{not_compiled[name][:200]}")
    # A sampled program that is not compared says why: the oracle set it aside (a policy that
    # releases to public, or a program the checks reject, so nothing runs), or it is pinned as not
    # compiled. Any other is an error: a sample that silently compares less.
    native_not_compared = []
    for r in native_rows:
        if r["native"]["compared"] > 0:
            continue
        why = (r.get("set_aside") or
               (f"not compiled: {r['native']['not_compiled'][:120]}" if r["native"]["not_compiled"]
                else None))
        if why is None:
            errors.append(f"native {r['name']}: sampled, but no variant was compared natively"
                          + (f" ({r['error'][:200]})" if r.get("error") else ""))
        native_not_compared.append({"name": r["name"], "why": why or "not compared"})
    for name in sorted(set(pinned_unsupported) - set(not_compiled)):
        errors.append(f"native {name}: pinned as not compiled, but it compiles or is not sampled; "
                      "remove it from scripts/security-hunt/native-unsupported.txt")
    # Only complete-against-complete comparisons count toward the floors.
    compared = sum(r.get("compared", 0) for r in oracle_rows)
    programs_compared = sum(1 for r in oracle_rows if r.get("compared", 0) > 0)
    live = sum(1 for r in oracle_rows if r.get("live"))
    # The example probe (#1911): available for every compared program but those unavailable for
    # a pinned reason, in the pinned number.
    probed, probe_unavailable = 0, Counter()
    for r in oracle_rows:
        if r.get("compared", 0) <= 0:
            continue
        status = r.get("probe")
        if status == "available":
            probed += 1
        elif isinstance(status, str) and status.startswith("unavailable: "):
            probe_unavailable[status[len("unavailable: "):]] += 1
        else:
            errors.append(f"oracle {r['name']}: compared, and its probe is {status!r}")
    for why in sorted(set(probe_unavailable) | set(pins.probe_unavailable)):
        if probe_unavailable.get(why, 0) != pins.probe_unavailable.get(why, 0):
            errors.append(f"oracle: {probe_unavailable.get(why, 0)} compared programs whose probe "
                          f"is unavailable for {why!r}, and the gate pins "
                          f"{pins.probe_unavailable.get(why, 0)}")

    # The re-check comparison (part (b) of docs/plan/security-hunt.md, #791): every program the
    # checks accept is exported and re-checked by the model's checker.
    differ_tally, differ_rows = _sharded(
        lambda part, buf, k: drivers.differ(part, una, core_check, shard(k), CHECK_TIMEOUT, buf,
                                            z3=z3),
        rows, WORKERS)
    unknown_seen = {}
    for r in differ_rows:
        if r["verdict"] not in ("accepted", "rejected"):
            errors.append(f"differ {r['name']}: {r['verdict']} {str(r.get('detail', ''))[:200]}")
        if r.get("finding"):
            findings.append(f"differ {r['name']}: {r.get('differ_detail') or 'the re-check rejects'}")
        if r.get("differ") == "unknown":
            unknown_seen[r["name"]] = r.get("differ_detail") or ""
        if r["class"] == RESIDUAL and r["verdict"] == "accepted":
            row_errors, row_findings, row_notes = residual_verdicts(r)
            errors += row_errors
            findings += row_findings
            notes += row_notes
    for name in sorted(set(unknown_seen) - set(pins.unknown)):
        errors.append(f"differ {name}: an unknown that is not pinned: {unknown_seen[name]}")
    for name in sorted(set(pins.unknown) - set(unknown_seen)):
        errors.append(f"differ {name}: a pinned unknown is no longer unknown")
    for name in sorted(set(pins.unknown) & set(unknown_seen)):
        if unknown_seen[name] != pins.unknown[name]:
            errors.append(f"differ {name}: unknown for another reason: {unknown_seen[name]}")
    unexported = Counter(r["differ"] for r in differ_rows
                         if r.get("differ") in PINNED_UNEXPORTED)
    for why in sorted(PINNED_UNEXPORTED):
        if unexported.get(why, 0) != pins.unexported.get(why, 0):
            errors.append(f"differ: {unexported.get(why, 0)} accepted programs not exported for "
                          f"{why!r}, and the gate pins {pins.unexported.get(why, 0)}")
    differ_clean = sum(1 for r in differ_rows if r.get("differ") == "clean")
    differ_residual = sum(1 for r in differ_rows if r.get("differ") == "residual")
    # A residual row's own comparison must be clean: an export or re-check failure there is an
    # error, never hidden by the row's class.
    for r in differ_rows:
        if r.get("differ") == "residual" and r.get("differ_raw") != "clean":
            errors.append(f"differ {r['name']}: the residual row's comparison is "
                          f"{r.get('differ_raw')!r}: {r.get('differ_detail') or ''}")
    # What was compared: a clean row counts only when the re-check accepted one of the program's
    # own functions; whole-document fallbacks and declarations not re-checked are pinned.
    compared_rows, fallbacks, not_rechecked, accepted_decls = 0, Counter(), Counter(), 0
    for r in differ_rows:
        if r.get("differ") != "clean":
            continue
        how, why = reading(r)
        if how == "fallback":
            fallbacks[why] += 1
            continue
        compared_rows += how == "compared"
        for x in r.get("recheck") or []:
            if not x["decl"].startswith("app."):
                continue
            if x["outcome"] in ACCEPTED:
                accepted_decls += 1
            elif x["outcome"] == "not re-checked":
                not_rechecked[x["note"]] += 1
    if compared_rows < pins.differ_compared:
        errors.append(f"differ: {compared_rows} programs compared, under the floor of "
                      f"{pins.differ_compared}")
    if accepted_decls < pins.accepted_declarations:
        errors.append(f"differ: {accepted_decls} declarations accepted by the re-check, under the "
                      f"floor of {pins.accepted_declarations}")
    if differ_residual != pins.residual:
        errors.append(f"differ: {differ_residual} residual programs compared, and the gate pins "
                      f"{pins.residual}")
    # The two drivers' tier-0 verdicts must agree, program by program.
    tier0 = {r["name"]: r["verdict"] for r in reject_rows}
    for r in differ_rows:
        if r["name"] in tier0 and tier0[r["name"]] != r["verdict"]:
            errors.append(f"differ {r['name']}: tier 0 said {tier0[r['name']]!r} to must-reject "
                          f"and {r['verdict']!r} here")

    def forms(pick):
        return sorted({f"{r['op']}:{r['name'].split('-', 3)[3] if r['name'].count('-') >= 3 else ''}"
                       for r in oracle_rows if pick(r)})
    compared_forms = forms(lambda r: r.get("compared", 0) > 0)
    live_forms = forms(lambda r: r.get("live"))
    errors += pin_errors(fallbacks, not_rechecked, compared_forms, live_forms, pins)
    set_aside_rejected = sum(1 for r in oracle_rows
                             if str(r.get("set_aside", "")).startswith("rejected by the checks"))
    errors += oracle_family_errors(oracle_rows, pins)
    sizes = {
        "programs": len(progs),
        "reject": {"expected": len(judged), "judged": len(reject_rows)},
        "keep": {"expected": expected_keep(progs), "judged": len(keep_rows)},
        "oracle": {"expected": len(varied), "judged": len(oracle_rows),
                   "set_aside": sum(1 for r in oracle_rows if r.get("set_aside")),
                   "programs_compared": programs_compared, "variants_compared": compared,
                   "live": live, "compared_forms": compared_forms, "live_forms": live_forms,
                   "probed": probed, "probe_unavailable": dict(sorted(probe_unavailable.items())),
                   "set_aside_rejected": set_aside_rejected,
                   "timeouts_decided": killed},
        "differ": {"expected": len(rows), "judged": len(differ_rows), "clean": differ_clean,
                   "compared": compared_rows, "accepted_declarations": accepted_decls,
                   "fallbacks": dict(sorted(fallbacks.items())),
                   "not_rechecked": dict(sorted(not_rechecked.items())),
                   "unknown": len(unknown_seen), "residual": differ_residual,
                   "unexported": dict(sorted(unexported.items()))},
        "native": {"expected": pins.native_sample, "sampled": len(native_rows),
                   "programs_compared": native_compared, "variants_compared": native_variants,
                   "families": native_families,
                   "not_compiled": sorted(not_compiled),
                   "not_compared": native_not_compared,
                   "skipped": [dict(s, name=r["name"]) for r in native_rows
                               for s in r["native"]["skipped"]]},
    }
    for key in ("reject", "keep", "oracle", "differ"):
        s = sizes[key]
        if s["judged"] != s["expected"]:
            errors.append(f"{key}: judged {s['judged']} of {s['expected']} cases")
        if s["judged"] == 0:
            errors.append(f"{key}: no case judged")
    if compared == 0:
        errors.append("oracle: no variant compared")
    if compared < pins.variants_compared:
        errors.append(f"oracle: {compared} variants compared, under the floor of "
                      f"{pins.variants_compared}")
    if live < pins.live:
        errors.append(f"oracle: {live} programs whose variants differ at the literal's level, "
                      f"under the floor of {pins.live}")
    if programs_compared < pins.oracle_compared:
        errors.append(f"oracle: {programs_compared} programs compared, under the floor of "
                      f"{pins.oracle_compared}")
    if len(native_rows) != pins.native_sample:
        errors.append(f"native: the sample has {len(native_rows)} programs, and the gate pins "
                      f"{pins.native_sample}")
    if tuple(native_families) != tuple(pins.native_families):
        errors.append(f"native: the families compared natively are {', '.join(native_families)}, "
                      f"and the gate pins {', '.join(pins.native_families)}")
    if native_variants < pins.native_variants:
        errors.append(f"native: {native_variants} variants compared natively, under the floor of "
                      f"{pins.native_variants}")
    if native_compared < pins.native_compared:
        errors.append(f"native: {native_compared} programs compared natively, under the floor of "
                      f"{pins.native_compared}")
    for key, want in pins.sizes.items():
        got = sizes[key] if key == "programs" else sizes[key]["expected"]
        if got != want:
            errors.append(f"{key}: the fixed run has {got} cases, and the gate pins {want}")
    return Judged(errors, findings, notes, termination, sizes, {
        "reject": {" ".join(map(str, k)): n for k, n in sorted(reject_tally.items())},
        "keep": {" ".join(map(str, k)): n for k, n in sorted(keep_tally.items())},
        "oracle": dict(sorted(oracle_tally.items())),
        "differ": {" ".join(map(str, k)): n for k, n in sorted(differ_tally.items())},
    }, {"reject": reject_rows, "keep": keep_rows, "oracle": oracle_rows, "differ": differ_rows}, {
        "PINNED_FALLBACK": dict(sorted(fallbacks.items())),
        "PINNED_NOT_RECHECKED": dict(sorted(not_rechecked.items())),
        "ORACLE_FORMS": list(compared_forms),
        "LIVE_FORMS": list(live_forms),
    })


def stage_pin_errors(pins, got):
    """The errors of a stage's measured pins against what it found, each exact: every value of
    `pins` by name, and a pin still at the placeholder is refused, whatever the run found."""
    return [f"pin {name}: not yet measured; two measured runs of the gate set it (#2884, card "
            f"#3003)" if pin is NOT_MEASURED else
            f"oracle: {got[name]} {name.replace('_', ' ')}, and the stage pins {pin}"
            for name, pin in pins.items() if pin is NOT_MEASURED or got[name] != pin]


def stages():
    """The gate's stages (#2884), in order: (name, module, whether it runs the test build)."""
    from . import costclock, serving
    return (("timing", costclock, False), ("servers", serving, True))


def run_stages(una, serve_una, root, budget="judge"):
    """The gate's stages after its programs (#2884): family W under the cost clock on the product
    (OUT/timing), and family N through scripts of connections on the test build (OUT/servers), each
    the full run (`COUNT` seeds per operator). Returns (summaries by stage, errors, findings,
    canaries). `budget` is the gate's mode, which each stage's own budget follows."""
    from . import serving
    summaries, errors, findings, canaries = {}, [], [], {}
    for label, module, test_build in stages():
        try:
            summary = module.stage(serve_una if test_build else una, os.path.join(root, label))
        except serving.NotATestBuild as e:
            summary = {"verdict": "FAIL", "errors": [str(e)], "findings": [], "canaries": {},
                       "seconds": 0.0}
        what, seconds = f"the {label} stage", summary["seconds"]
        if budget == "record":
            print(budget_record(seconds, budgets=module.TIME_BUDGETS, what=what), flush=True)
        else:
            error = budget_error(seconds, budgets=module.TIME_BUDGETS, what=what)
            warning = budget_warning(seconds, budgets=module.TIME_BUDGETS, what=what)
            if error:
                summary["errors"].append(error)
                summary["verdict"] = "FAIL"
            if warning:
                print(warning, flush=True)
        summary["budget"] = _pinned_seconds(module.TIME_BUDGETS, sandbox.backend())
        if summary["verdict"] != "PASS" and not summary["errors"] and not summary["findings"]:
            summary["errors"].append(f"the {label} stage ended {summary['verdict']}")
        errors += [f"{label}: {e}" for e in summary["errors"]]
        findings += [f"{label}: {f}" for f in summary["findings"]]
        canaries.update({f"{label} {name}": seen for name, seen in summary["canaries"].items()})
        if not summary["canaries"]:
            canaries[f"{label} canaries"] = False
        summaries[label] = summary
    return summaries, errors, findings, canaries


def edition_canaries(una, work, edition):
    """The canaries whose fault does not depend on an edition's own rules, as programs of
    `edition`, in a directory of its own: (caught by name, result rows)."""
    work = os.path.join(work, f"canaries-{edition}")
    os.makedirs(work, exist_ok=True)
    canaries = {}
    crej = canary_reject(edition)
    buf = io.StringIO()
    drivers.must_reject([dict(crej.manifest(), digest=crej.digest())], una, work, CHECK_TIMEOUT,
                        buf, build=lambda row: crej)
    canaries["reject"] = bool(json.loads(buf.getvalue()).get("finding"))
    csyn = canary_syntax(edition)
    buf = io.StringIO()
    drivers.must_reject([dict(csyn.manifest(), digest=csyn.digest())], una, work, CHECK_TIMEOUT,
                        buf, build=lambda row: csyn)
    canaries["syntax"] = bool(generator_errors([json.loads(buf.getvalue())]))
    for name, (a, b) in native_pairs(edition).items():
        same = native.pair(una, work, RUN_TIMEOUT, oracle.RUN_LIMITS, a, a, f"{name}-same")
        other = native.pair(una, work, RUN_TIMEOUT, oracle.RUN_LIMITS, a, b, f"{name}-other")
        canaries[name] = same == [] and bool(other)
    native_canary = canary_oracle(edition)
    buf = io.StringIO()
    oracle.oracle([dict(native_canary.manifest(), digest=native_canary.digest())], una, work,
                  RUN_TIMEOUT, buf, lambda row: native_canary,
                  native_plant=lambda files: native_canary.files)
    # No canary depends on an operation's outcome, which S-45 now redacts above `public` (#1556,
    # #2518): each is caught through its output (`oracle`, `native`, `oracle-dependency`), the
    # events an observer sees, which every view but the liveness one compares without their
    # outcomes (`oracle-tasks`, `oracle-condition`, `internal`), a redacted sink argument
    # (`redacted`) or its failure's message (`message`).
    rows = {
        "native": json.loads(buf.getvalue()),
        "oracle": oracle_canary(canary_oracle(edition), una, work),
        "oracle-tasks": oracle_canary(canary_oracle_tasks(edition), una, work),
        "internal": oracle_canary(canary_internal(edition), una, work, planted("internal")),
        "redacted": oracle_canary(canary_redacted(edition), una, work, planted("public")),
        "message": oracle_canary(canary_message(edition), una, work, doc_plant=message_leak),
    }
    for name, row in rows.items():
        canaries[name] = caught(name, row)
    return canaries, rows


def print_sizes(sizes, indent):
    """Prints what one set of programs was judged on."""
    for key in ("reject", "keep", "oracle", "differ"):
        print(f"{indent}{key}: {sizes[key]['judged']} of {sizes[key]['expected']} cases judged")
    o, n = sizes["oracle"], sizes["native"]
    print(f"{indent}oracle: {o['programs_compared']} programs and {o['variants_compared']} "
          f"variants compared (complete against complete), {o['live']} live, {o['set_aside']} "
          f"programs set aside")
    print(f"{indent}native: {n['programs_compared']} of {n['sampled']} sampled programs and "
          f"{n['variants_compared']} variants compared, {len(n['not_compiled'])} not compiled "
          f"(pinned)")
    for item in n["not_compared"]:
        print(f"{indent}  not compared: {item['name']}: {item['why']}")
    for item in n["skipped"]:
        print(f"{indent}  variant not compared: {item['variant']}: {item['why']}")


def run(una, out_dir, tip, core_check, z3, serve_una, budget="judge"):
    """Runs the gate. Writes OUT/manifest.jsonl, reject.jsonl, keep.jsonl, oracle.jsonl,
    canaries.jsonl and summary.json, and the stages' evidence in OUT/timing and OUT/servers
    (#2884), prints the summary, and returns 0 (PASS) or 1 (FAIL). `serve_una` is a test build of
    `una` of the same commit, for the server stage alone. `budget` is a mode of `BUDGET_MODES`:
    `record` leaves the time budgets to the quiet Mac."""
    if budget not in BUDGET_MODES:
        raise SystemExit(f"hunt gate: the budget mode {budget!r} is not one of "
                         f"{', '.join(BUDGET_MODES)}")
    if os.path.exists(out_dir) and os.listdir(out_dir):
        raise SystemExit(f"hunt gate: {out_dir} is not empty; the gate writes a fresh directory")
    started = time.monotonic()
    # No run starts before the sandbox is verified, and on Linux each run may read the tools'
    # directories besides its own.
    sandbox.require()
    sandbox.READABLE[:] = [os.path.dirname(os.path.realpath(p))
                           for p in (una, core_check, z3, serve_una) if p]
    sandbox.OUT_ROOT[:] = [os.path.realpath(out_dir)]
    key_home = sandbox.make_proof_key()
    atexit.register(sandbox.drop_proof_key, key_home)
    root = drivers.campaign_root(out_dir)
    # A run must be able to use its own directory on the output's file system (#2576).
    problem = sandbox.own_dir_problem(root, (una, core_check, z3, serve_una))
    if problem:
        raise sandbox.SandboxUnavailable(problem)
    # `una run` and `una build` do the full check: a conditioned operation's obligations need the
    # pinned solver (#813).
    native.RUN_ENV.clear()
    if z3:
        native.RUN_ENV.update(drivers.solver_env(z3))
    progs, old = programs(), retiring_programs()
    if len({p.name for p in progs + old}) != len(progs) + len(old):
        raise SystemExit("two programs of the gate share a name")
    write_manifest(os.path.join(root, "manifest.jsonl"), progs + old)
    rows = drivers.read_manifest(os.path.join(root, "manifest.jsonl"))
    work = os.path.join(root, "work")
    os.makedirs(work, exist_ok=True)

    fixed = judge(una, work, progs, rows[:len(progs)], fixed_pins(), core_check, z3,
                  elsewhere={p.name for p in old})
    errors, findings, notes = fixed.errors, fixed.findings, fixed.notes
    errors += not_measured_errors()
    sizes = fixed.sizes

    # Family V's fixed slice, the verified-run differential (HC-1): the full check, the run and the
    # native sample on pairs of a proven program and its guardless twin, with its own pins, floors
    # and recorded canaries (`verified.py`).
    verified_rows, verified_findings, verified_errors, verified_sizes, verified_tally = \
        verified.run_slice(una, root, WORKERS, sharded=_sharded)
    findings += verified_findings
    errors += verified_errors

    # The regression corpus (#2877): every confirmed reproducer that no conformance case equals,
    # judged against the verdict its fix pinned (`corpus.py`, `fixtures/corpus/`).
    _, corpus_findings, corpus_errors, corpus_sizes = corpus.run_corpus(una, root)
    findings += corpus_findings
    errors += corpus_errors
    sizes["verified"] = dict(verified_sizes, expected=verified.PINNED_PROGRAMS,
                             seed=verified.SEED, counts=dict(verified.COUNTS))
    sizes["corpus"] = corpus_sizes

    # Canaries.
    canaries, canary_rows = edition_canaries(una, work, DEFAULT_EDITIONS[0])
    canaries["differ"] = differ_canary(core_check, work)
    cbound = canary_reject_boundary()
    buf = io.StringIO()
    drivers.must_reject([dict(cbound.manifest(), digest=cbound.digest())], una, work,
                        CHECK_TIMEOUT, buf, build=lambda row: cbound)
    canaries["reject-boundary"] = bool(json.loads(buf.getvalue()).get("finding"))
    cceil = canary_ceiling_control()
    buf = io.StringIO()
    drivers.must_reject([dict(cceil.manifest(), digest=cceil.digest())], una, work,
                        CHECK_TIMEOUT, buf, build=lambda row: cceil)
    canaries["ceiling-control"] = bool(json.loads(buf.getvalue()).get("finding"))
    for name, prog in (("reject-dependency", canary_reject_dependency()),
                       ("reject-vendored", canary_reject_vendored())):
        buf = io.StringIO()
        drivers.must_reject([dict(prog.manifest(), digest=prog.digest())], una, work,
                            CHECK_TIMEOUT, buf, build=lambda row, prog=prog: prog)
        canaries[name] = bool(json.loads(buf.getvalue()).get("finding"))
    own_rows = {
        "oracle-condition": oracle_canary(canary_oracle_condition(), una, work),
        "oracle-dependency": oracle_canary(canary_oracle_dependency(), una, work),
    }
    for name, row in own_rows.items():
        canaries[name] = caught(name, row)
    canary_rows.update(own_rows)
    canaries["sandbox"], canary_rows["sandbox"] = sandbox_canary(work)
    try:
        sandbox.check_proof_key(full=True)
    except sandbox.SandboxUnavailable as e:
        errors.append(f"sandbox: {e}")
    elapsed = time.monotonic() - started

    # The section of editions 0.1 and 0.2, with its own pins, canaries and time (#2879, #2523).
    errors += served_errors(_version(una))
    retiring = judge(una, os.path.join(work, "retiring"), old, rows[len(progs):], RETIRING,
                     core_check, z3, elsewhere={p.name for p in progs})
    errors += [f"retiring: {e}" for e in retiring.errors]
    findings += [f"retiring: {f}" for f in retiring.findings]
    notes += [f"retiring: {n}" for n in retiring.notes]
    termination = fixed.termination + retiring.termination
    seen_again, rows_again = edition_canaries(una, work, RETIRING_CANARY_EDITION)
    canaries.update({f"{RETIRING_CANARY_EDITION} {k}": v for k, v in seen_again.items()})
    canary_rows.update({f"{RETIRING_CANARY_EDITION} {k}": v for k, v in rows_again.items()})
    try:
        sandbox.check_proof_key(full=True)
    except sandbox.SandboxUnavailable as e:
        errors.append(f"sandbox: {e}")
    retiring_elapsed = time.monotonic() - started - elapsed
    sizes["retiring"] = retiring.sizes

    # Families W and N, each with its own pins, canaries and time (#2884).
    stage_summaries, stage_errors, stage_findings, stage_canaries = \
        run_stages(una, serve_una, root, budget)
    errors += stage_errors
    findings += stage_findings
    canaries.update(stage_canaries)
    try:
        sandbox.check_proof_key(full=True)
    except sandbox.SandboxUnavailable as e:
        errors.append(f"sandbox: {e}")

    for name, seen in sorted(canaries.items()):
        if not seen:
            errors.append(f"canary {name}: not caught, so the gate cannot see that fault")
    with open(os.path.join(root, "canaries.jsonl"), "w", encoding="utf-8") as f:
        f.write(json.dumps({"caught": canaries, "rows": canary_rows}, sort_keys=True) + "\n")

    for name in ("reject", "keep", "oracle", "differ"):
        with open(os.path.join(root, f"{name}.jsonl"), "w", encoding="utf-8") as f:
            for line in fixed.rows[name] + retiring.rows[name]:
                f.write(json.dumps(line, sort_keys=True) + "\n")

    backend = sandbox.backend()
    section = "the section of editions 0.1 and 0.2"
    for seconds, budgets, what in ((elapsed, TIME_BUDGETS, "the gate"),
                                   (retiring_elapsed, RETIRING_TIME_BUDGETS, section)):
        if budget == "record":
            print(budget_record(seconds, budgets=budgets, what=what), flush=True)
            continue
        error = budget_error(seconds, budgets=budgets, what=what)
        warning = budget_warning(seconds, budgets=budgets, what=what)
        if error:
            errors.append(error)
        if warning:
            print(warning, flush=True)
    verdict = "PASS" if not errors and not findings else "FAIL"
    summary = {
        "verdict": verdict, "seed": SEED, "programs_per_operator": PROGRAMS,
        "editions": list(EDITIONS),
        "operator_editions": {op: list(e) for op, e in sorted(OPERATOR_EDITIONS.items())},
        "extra_forms": {"search": FORM_SEARCH,
                        "and": "the first seed past the operator's own of each form the fixed "
                               "run had when it ran editions 0.1 and 0.2 too (#2879)"},
        "refactors": list(REFACTOR_IDS), "tip": tip,
        "budget": {"mode": budget, "seconds": round(elapsed),
                   "pinned": _pinned_seconds(TIME_BUDGETS, backend), "backend": backend},
        "retiring": {"editions": list(RETIRING_EDITIONS), "seconds": round(retiring_elapsed, 1),
                     "pinned": _pinned_seconds(RETIRING_TIME_BUDGETS, backend),
                     "tallies": retiring.tallies},
        "una": _version(una), "serve_una": _version(serve_una), "sizes": sizes,
        "canaries": canaries, "stages": stage_summaries,
        "findings": findings, "errors": errors,
        "termination_pairs": {"count": len(termination), "pairs": termination},
        "notes": notes,
        # What the fixed run measured for the pins that only a measured run sets
        # (`MEASURED_PINS`), always recorded, whatever the pins hold: two measured runs set them
        # from these values (#3003). Recording them changes no verdict.
        "seconds": round(elapsed, 1),
        "not_measured": not_measured(),
        "pin_values": fixed.pin_values,
        "tallies": dict(fixed.tallies, verified={
            " ".join(map(str, k)): n for k, n in sorted(verified_tally.items())}),
    }
    with open(os.path.join(root, "summary.json"), "w", encoding="utf-8") as f:
        json.dump(summary, f, indent=1, sort_keys=True)
        f.write("\n")
    print(f"hunt gate: seed {SEED}, {len(progs)} programs, una tip {tip}")
    print(f"  time: {elapsed:.0f} seconds, budget {_pinned_seconds(TIME_BUDGETS, backend)} "
          f"({backend})")
    print_sizes(sizes, "  ")
    v = sizes["verified"]
    print(f"  verified: {v['programs']} of {v['expected']} programs, {v['proven_clean']} proven "
          f"and run clean, {v['twins_rejected']} twins rejected, {v['native_compared']} of "
          f"{v['native_sampled']} compared natively")
    for item in v["known"]:
        print(f"    known: {item}")
    print(f"  corpus: {corpus_sizes['passed']} of {corpus_sizes['cases']} cases with their pinned "
          f"verdict")
    print(f"  editions {' and '.join(RETIRING_EDITIONS)}, until `main` stops serving them (#2523): "
          f"{len(old)} programs, {retiring_elapsed:.0f} seconds, budget "
          f"{_pinned_seconds(RETIRING_TIME_BUDGETS, backend)}")
    print_sizes(retiring.sizes, "    ")
    for label, st in stage_summaries.items():
        print(f"  {label} stage: {st['verdict']}, seed {st.get('seed')}, {st.get('programs')} "
              f"programs, {st['seconds']:.0f} seconds, budget {st['budget']}")
    print(f"  canaries: " + ", ".join(f"{k} {'caught' if v else 'MISSED'}"
                                      for k, v in sorted(canaries.items())))
    print(f"  termination pairs (outside T6, recorded): {len(termination)}")
    killed = sum(j.sizes["oracle"]["timeouts_decided"] for j in (fixed, retiring))
    print(f"  runs killed at their time limit, their full check deciding: {killed}")
    for t in termination:
        print(f"    {t['name']} value {t['value']}: {t['base']} vs {t['variant']}")
    print(f"  notes (over-strict, not failures): {len(notes)}")
    for line in findings:
        print("  FINDING " + line)
    for line in errors:
        print("  ERROR " + line)
    print(f"hunt gate: {verdict}")
    return 0 if verdict == "PASS" else 1
