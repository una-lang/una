"""Operator families (docs/plan/security-hunt-generators.md §4). Each operator is a
function `(seed, edition) -> Program`, registered in `OPERATORS` by its id."""

from . import (boundaries, composed, composed2, concurrency, conditions, dependencies, fragment,
               generics, handlers, keys, loops, numerics, ordering, payloads, registry, servers,
               sums, timing, trusted, verified)

OPERATORS = {}
OPERATORS.update(trusted.OPERATORS)
OPERATORS.update(handlers.OPERATORS)
OPERATORS.update(keys.OPERATORS)
OPERATORS.update(payloads.OPERATORS)
OPERATORS.update(generics.OPERATORS)
OPERATORS.update(concurrency.OPERATORS)
OPERATORS.update(sums.OPERATORS)
OPERATORS.update(ordering.OPERATORS)
OPERATORS.update(fragment.OPERATORS)
OPERATORS.update(composed.OPERATORS)
OPERATORS.update(composed2.OPERATORS)
OPERATORS.update(boundaries.OPERATORS)
OPERATORS.update(conditions.OPERATORS)
OPERATORS.update(dependencies.OPERATORS)
OPERATORS.update(registry.OPERATORS)

# Family W, tasks and time (#973), runs under the cost clock in the gate's timing stage (#2884)
# and `hunt timing`, never in the release gate's fixed run, which runs every operator of
# `OPERATORS`: so it is kept apart, with a seed of its own.
TIMING_OPERATORS = dict(timing.OPERATORS)

# Family N, servers (#1011), runs through a script of connections in the gate's server stage
# (#2884) and `hunt servers`, never in the release gate's fixed run: so it is kept apart too.
SERVER_OPERATORS = dict(servers.OPERATORS)

# Family L, long-running loop forms (#2908), runs in `hunt loops` alone, in editions 0.5 and 0.4,
# never in the release gate's fixed run: so it is kept apart too.
LOOP_OPERATORS = dict(loops.OPERATORS)

# Family M, numerics, dense values and the binding words of edition 0.5 (#2910, HC-7), runs in
# its own fixed slice (`hunt/numerics.py`), through must-reject, the oracle and its native sample,
# so the fixed run of `OPERATORS` and its pins stay unchanged: it is kept apart too.
NUMERIC_OPERATORS = dict(numerics.OPERATORS)

# Family V, the verified-run differential (#2876, HC-1), is judged by the full check and a run, in
# pairs of a proven program and its guardless twin (`hunt/verified.py`): its fixed slice is a
# section of the gate of its own, never the tier-0 drivers' run of `OPERATORS`. Its operators take
# `twin=False` besides the seed and the edition.
VERIFIED_OPERATORS = dict(verified.OPERATORS)

# The editions of the fixed run, by operator: 0.3 unless the operator's family says otherwise; one
# of edition 0.4's packages (families D and Y) runs 0.3, as the edition gate's probe, and 0.4.
DEFAULT_EDITIONS = ("0.3",)
OPERATOR_EDITIONS = {**dependencies.EDITIONS_BY_OP, **registry.EDITIONS_BY_OP}
# Editions 0.1 and 0.2 leave `main` with ADR 0140's switch (#2523), which makes a package that
# names either U7002, so the fixed run names neither. Until the switch, `main` serves both with
# their promise unchanged (ADR 0140 rule 2), so the gate still runs the programs it had in them, in
# a section of its own (`gate.retiring_programs`), which the switch deletes. The generators keep
# their branches for 0.1 and 0.2 until the code of those editions is removed (ADR 0140 §9, card 6).
RETIRING_EDITIONS = ("0.1", "0.2")


def editions_of(op):
    return OPERATOR_EDITIONS.get(op, DEFAULT_EDITIONS)


def family_of(op):
    return op.rstrip("0123456789")


# The seeds of each operator in the fixed run, before the forms below. An operator of edition 0.3
# alone runs `PROGRAMS_PER_OPERATOR`: before #2879 it had 100 programs, 50 seeds in each of two
# editions, and up to about 40 more in an edition 0.3 sample; 120 seeds keep every family, in the
# fixed run alone, at or above the seeds, the forms and the oracle's programs it had then, so the
# run needs no other change when editions 0.1 and 0.2 leave (#2523). An operator of families D and
# Y, whose editions do not change, keeps `BEFORE_2879_COUNT` seeds in each.
PROGRAMS_PER_OPERATOR = 120


def seed_count(op, programs=PROGRAMS_PER_OPERATOR):
    """The seeds of `op` in a fixed run of `programs` seeds per operator of edition 0.3 alone."""
    return programs if editions_of(op) == DEFAULT_EDITIONS else BEFORE_2879_COUNT


# The run before #2879, whose forms the fixed run keeps: `BEFORE_2879_COUNT` seeds of every operator
# in each of its editions of then, 0.1 and 0.2 but for families B and Q (0.2 and 0.3) and D and Y
# (0.3 and 0.4, unchanged), and the edition 0.3 sample of the others, whose forms were those of
# their 0.2 programs (#818).
BEFORE_2879_COUNT = 50
BEFORE_2879_EDITIONS = {**boundaries.EDITIONS, **conditions.EDITIONS, **OPERATOR_EDITIONS}


def editions_before_2879(op):
    return BEFORE_2879_EDITIONS.get(op, RETIRING_EDITIONS)


def forms_before_2879(op, seed_of):
    """The forms (variants) the fixed run gave `op` before #2879, whose `i`-th seed is
    `seed_of(i)`."""
    return {OPERATORS[op](seed_of(i), ed).variant
            for i in range(BEFORE_2879_COUNT) for ed in editions_before_2879(op)}


# How far past the fixed run's seeds `extra_forms` looks for a form those seeds miss.
FORM_SEARCH = 1000


def extra_forms(op, seed_of, count, have=None):
    """The programs that the fixed run of `op` adds past its first `count` seeds, whose `i`-th seed
    is `seed_of(i)`, and the forms it cannot cover. For each form the run gave `op` before #2879
    (`forms_before_2879`) that none of the first `count` seeds gives in an edition of `op`, the
    first index past `count`, within `FORM_SEARCH`, that does, with that edition: (index, edition)
    pairs in order. So the fixed run has every form of every edition by itself, as the edition 0.3
    sample ran every form of every edition before (#818); a form not found is returned as not
    covered, and the gate fails closed on it. `have`, when given, is the set of forms of the first `count`
    seeds, which the caller has built already."""
    eds = editions_of(op)
    if eds == editions_before_2879(op) and count >= BEFORE_2879_COUNT:
        # The same editions and at least the same seeds: every form of before is among them.
        return [], set()
    if have is None:
        have = {OPERATORS[op](seed_of(i), ed).variant for i in range(count) for ed in eds}
    missing = forms_before_2879(op, seed_of) - have
    added = []
    for i in range(count, count + FORM_SEARCH):
        if not missing:
            break
        for ed in eds:
            form = OPERATORS[op](seed_of(i), ed).variant
            if form in missing:
                added.append((i, ed))
                missing.discard(form)
    return added, missing


def editions_for(op, i):
    """The editions of the `i`-th program of the fixed run of `op` among its first seeds: every
    edition of `op`."""
    return editions_of(op)
