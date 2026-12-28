"""The hunt's command line.

    python3 -m hunt gen --ops T1,T4 --count 50 --seed 7 --out DIR
    python3 -m hunt reject --manifest DIR/manifest.jsonl --una PATH --root DIR
    python3 -m hunt keep --manifest DIR/manifest.jsonl --una PATH --root DIR
    python3 -m hunt repro --op T4 --seed SEED --edition 0.3 --out DIR
    python3 -m hunt gate --una PATH --out DIR --tip SHA --core-check PATH --z3 PATH --serve-una PATH
    python3 -B -m hunt timing --una PATH --out DIR [--seed 973] [--count 40] [--z3 PATH]
    python3 -B -m hunt servers --una PATH --out DIR [--seed 1011] [--count 40] [--z3 PATH]
    python3 -B -m hunt loops --una PATH --out DIR [--seed 2908] [--count 20] [--workers 2]
    python3 -B -m hunt numerics --una PATH --out DIR [--z3 PATH] [--workers 4]
    python3 -B -m hunt verified --una PATH --out DIR --z3 PATH [--seed 2811] [--count N] [--workers 4]
    python3 -B -m hunt corpus --una PATH --out DIR [--z3 PATH]
    python3 -B -m hunt explore --seed-from-date --una PATH --out DIR [--count N] [--dry-run]
    python3 -B -m hunt saturation record|triage|sweep|legs|export|show --tsv FILE ...

`gen --ops W` and `repro --op W1` reach family W (tasks and time, #973), which no default
selection includes: the gate's timing stage runs it, through must-reject and the oracle under the
cost clock (`spec/27 §8` rule 6, `hunt/costclock.py`), and `timing` runs that stage alone. Likewise
`gen --ops N` and `repro --op N1` reach family N (servers, #1011), which the gate's server stage
runs through scripts of connections (`spec/31 §8` rule 6, `hunt/serving.py`) with a test build of
`una` (`--serve-una`), and `servers` runs that stage alone (#2884). `gen --ops L` and
`repro --op L1` reach family L (long-running loop forms, #2908), in editions 0.5 and 0.4, which
`loops` runs through must-reject, the oracle, the accounting oracle and the verified run
(`hunt/longrun.py`). `gen --ops M` and `repro --op M1` reach family M (numerics, dense
values and the binding words of edition 0.5, #2910), whose fixed slice `numerics` runs through
must-reject, the oracle and its native sample (`hunt/numerics.py`). And `gen --ops V` and
`repro --op V1 [--twin]` reach family V (the verified-run differential, #2876), whose pairs of a
proven program and its guardless twin `verified` judges through the full check, the run and the
native sample (`hunt/verified.py`); its fixed slice is also a section of `gate`. `corpus` judges
the regression corpus, every confirmed reproducer of a finding pinned with its fixed verdict
(`hunt/corpus.py`, #2877), also a section of `gate`.

`explore` is the exploratory run (#2907, `hunt/explore.py`): every family on a seed drawn from the
date, over editions 0.3 to 0.5. `saturation` keeps its counters and writes the record of a triaged
round (`hunt/saturation.py`). Both write only outside every Git repository, and send nothing.

`gen`, `repro` and `saturation` only write files. `reject`, `keep`, `gate`, `timing`, `servers`,
`loops`, `numerics`, `verified`, `corpus` and `explore` run the compiler, which is heavy work: only
in a machine slot. `gate` is the release gate's fixed run (`hunt/gate.py`).
"""

import argparse
import os
import sys
from collections import Counter

from . import corpus, costclock, drivers, explore, gate, longrun, numerics, saturation, serving
from . import verified
from .families import (LOOP_OPERATORS, NUMERIC_OPERATORS, OPERATORS, SERVER_OPERATORS,
                       TIMING_OPERATORS, VERIFIED_OPERATORS, family_of)
from .families.loops import EDITIONS as LOOP_EDITIONS
from .families.numerics import EDITIONS as NUMERIC_EDITIONS
from .families.servers import EDITIONS as SERVER_EDITIONS
from .families.timing import EDITIONS as TIMING_EDITIONS
from .families.verified import EDITIONS_BY_OP as VERIFIED_EDITIONS
from .program import derive_seed, write_manifest


def select_ops(spec):
    if not spec:
        return sorted(OPERATORS, key=lambda o: (family_of(o), int(o[len(family_of(o)):])))
    out = []
    every = {**OPERATORS, **TIMING_OPERATORS, **SERVER_OPERATORS, **LOOP_OPERATORS,
             **NUMERIC_OPERATORS, **VERIFIED_OPERATORS}
    for part in spec.split(","):
        part = part.strip()
        if part in every:
            out.append(part)
        else:
            fam = [o for o in every if family_of(o) == part]
            if not fam:
                raise SystemExit(f"unknown operator or family {part}")
            out += sorted(fam, key=lambda o: int(o[len(part):]))
    return out


def cmd_gen(a):
    programs = []
    for op in select_ops(a.ops):
        for i in range(a.count):
            seed = derive_seed(a.seed, op, i)
            if op in VERIFIED_OPERATORS:
                # Family V: the proven program and its twin, in each edition of the operator.
                for edition in VERIFIED_EDITIONS[op]:
                    programs += [verified.build(op, seed, edition, False),
                                 verified.build(op, seed, edition, True)]
                continue
            # Families W and N have the constructs of edition 0.4 alone. `--editions gate` writes
            # the i-th program in the editions the gate gives it (`gate.gate_editions`: the fixed
            # run's, and those of the section of 0.1 and 0.2), so a sample of the gate's programs
            # can be checked outside it (#1911).
            editions = (TIMING_EDITIONS if op in TIMING_OPERATORS else
                        SERVER_EDITIONS if op in SERVER_OPERATORS else
                        LOOP_EDITIONS if op in LOOP_OPERATORS else
                        NUMERIC_EDITIONS if op in NUMERIC_OPERATORS else
                        gate.gate_editions(op, i) if a.editions == "gate" else a.editions.split(","))
            for edition in editions:
                programs.append(drivers._build(op, seed, edition))
    root = drivers.campaign_root(a.out)
    for p in programs:
        p.write(root)
    write_manifest(f"{root}/manifest.jsonl", programs)
    tally = Counter((p.op, p.cls) for p in programs)
    for (op, cls), n in sorted(tally.items()):
        print(f"{op}\t{cls}\t{n}")
    print(f"{len(programs)} programs in {root}")


def cmd_repro(a):
    if a.op in VERIFIED_OPERATORS:
        p = verified.build(a.op, a.seed, a.edition, a.twin)
    elif a.twin:
        raise SystemExit("--twin is for the operators of family V")
    else:
        p = drivers._build(a.op, a.seed, a.edition)
    path = p.write(drivers.campaign_root(a.out))
    print(path)
    print(p.digest())


def cmd_run(a, which):
    rows = drivers.read_manifest(a.manifest)
    root = drivers.campaign_root(a.root)
    out_path = a.results or f"{root}/{which}.jsonl"
    with open(out_path, "w", encoding="utf-8") as out:
        if which == "reject":
            tally = drivers.must_reject(rows, a.una, root, a.timeout, out)
        elif which == "differ":
            tally = drivers.differ(rows, a.una, os.path.realpath(a.core_check), root,
                                   a.timeout, out,
                                   z3=os.path.realpath(a.z3) if a.z3 else None)
        else:
            tally = drivers.must_keep(rows, a.una, root, a.timeout, out,
                                      tuple(a.refactors.split(",")))
    for key, n in sorted(tally.items()):
        print("\t".join(map(str, key)) + f"\t{n}")
    print(out_path)


def main(argv=None):
    ap = argparse.ArgumentParser(prog="hunt")
    sub = ap.add_subparsers(dest="cmd", required=True)
    g = sub.add_parser("gen")
    g.add_argument("--ops", default="")
    g.add_argument("--count", type=int, default=10)
    g.add_argument("--seed", type=int, required=True)
    g.add_argument("--editions", default="0.3")
    g.add_argument("--out", required=True)
    r = sub.add_parser("repro")
    r.add_argument("--op", required=True)
    r.add_argument("--seed", type=int, required=True)
    r.add_argument("--edition", required=True)
    r.add_argument("--out", required=True)
    r.add_argument("--twin", action="store_true",
                   help="family V: the guardless twin of the program")
    for name in ("reject", "keep", "differ"):
        c = sub.add_parser(name)
        c.add_argument("--manifest", required=True)
        c.add_argument("--una", required=True)
        c.add_argument("--root", required=True)
        c.add_argument("--timeout", type=float, default=60)
        c.add_argument("--results")
        if name == "keep":
            c.add_argument("--refactors", default="R6,R9")
        if name == "differ":
            c.add_argument("--core-check", required=True,
                           help="the una-core-check executable (formal/.lake/build/bin)")
            c.add_argument("--z3", help="the solver for the residual class's full check "
                           "(#548); without it those rows are invalid")
    gt = sub.add_parser("gate")
    gt.add_argument("--una", required=True)
    gt.add_argument("--out", required=True)
    gt.add_argument("--tip", required=True)
    gt.add_argument("--core-check", required=True,
                    help="the una-core-check executable (formal/.lake/build/bin)")
    gt.add_argument("--z3", required=True, help="the pinned solver, for the residual rows")
    gt.add_argument("--serve-una", required=True,
                    help="a test build of una of the same commit (`--features test-hooks`), for "
                         "the server stage alone (#2884)")
    gt.add_argument("--budget", choices=gate.BUDGET_MODES, default="judge",
                    help="judge the whole-run time budget (the release gate), or record it only "
                         "(a hosted runner: the quiet Mac judges it, #2692)")
    tm = sub.add_parser("timing")
    tm.add_argument("--una", required=True)
    tm.add_argument("--out", required=True)
    tm.add_argument("--seed", type=int, default=costclock.SEED)
    tm.add_argument("--count", type=int, default=costclock.COUNT,
                    help="programs per operator of family W")
    tm.add_argument("--z3", help="the pinned solver: its directory goes first on the runs' PATH")
    sv = sub.add_parser("servers")
    sv.add_argument("--una", required=True, help="a test build of una (`--features test-hooks`)")
    sv.add_argument("--out", required=True)
    sv.add_argument("--seed", type=int, default=serving.SEED)
    sv.add_argument("--count", type=int, default=serving.COUNT,
                    help="programs per operator of family N")
    sv.add_argument("--z3", help="the pinned solver: its directory goes first on the runs' PATH")
    lp = sub.add_parser("loops")
    lp.add_argument("--una", required=True)
    lp.add_argument("--out", required=True)
    lp.add_argument("--seed", type=int, default=longrun.SEED)
    lp.add_argument("--count", type=int, default=longrun.COUNT,
                    help="programs of L4 per edition; the other operators take two per form")
    lp.add_argument("--per-form", type=int, default=longrun.PER_FORM,
                    help="programs per form and edition of L1, L2, L3 and L5")
    lp.add_argument("--workers", type=int, default=longrun.WORKERS)
    lp.add_argument("--z3", help="the pinned solver: its directory goes first on the runs' PATH")
    nm = sub.add_parser("numerics")
    nm.add_argument("--una", required=True)
    nm.add_argument("--out", required=True)
    nm.add_argument("--z3", help="the pinned solver: its directory goes first on the runs' PATH")
    nm.add_argument("--workers", type=int, default=numerics.WORKERS,
                    help="compiler runs at a time")
    vf = sub.add_parser("verified")
    vf.add_argument("--una", required=True)
    vf.add_argument("--out", required=True)
    vf.add_argument("--z3", required=True, help="the pinned solver, for the full check")
    vf.add_argument("--seed", type=int, default=verified.SEED)
    vf.add_argument("--count", type=int, default=None,
                    help="seeds per operator and edition of family V (default: the fixed "
                    "slice's, `verified.COUNTS`)")
    vf.add_argument("--workers", type=int, default=verified.WORKERS,
                    help="compiler runs at a time; a shared or loaded machine uses 2")
    cp = sub.add_parser("corpus")
    cp.add_argument("--una", required=True)
    cp.add_argument("--out", required=True)
    cp.add_argument("--z3", help="the pinned solver: its directory goes first on the runs' PATH")
    explore.add_parser(sub)
    saturation.add_parser(sub)
    a = ap.parse_args(argv)
    if a.cmd == "explore":
        return explore.main(a)
    if a.cmd == "saturation":
        return saturation.main(a)
    if a.cmd == "corpus":
        return corpus.run(os.path.realpath(a.una), a.out,
                          os.path.realpath(a.z3) if a.z3 else None)
    if a.cmd == "loops":
        longrun.WORKERS = a.workers
        return longrun.run(os.path.realpath(a.una), a.out, a.seed, a.count,
                           os.path.realpath(a.z3) if a.z3 else None, a.per_form)
    if a.cmd == "numerics":
        return numerics.run(os.path.realpath(a.una), a.out,
                            os.path.realpath(a.z3) if a.z3 else None, a.workers)
    if a.cmd == "verified":
        return verified.run(os.path.realpath(a.una), a.out, a.seed, a.count,
                            os.path.realpath(a.z3), a.workers)
    if a.cmd == "gate":
        return gate.run(os.path.realpath(a.una), a.out, a.tip, os.path.realpath(a.core_check),
                        os.path.realpath(a.z3), os.path.realpath(a.serve_una), a.budget)
    if a.cmd == "timing":
        return costclock.run(os.path.realpath(a.una), a.out, a.seed, a.count,
                             os.path.realpath(a.z3) if a.z3 else None)
    if a.cmd == "servers":
        return serving.run(os.path.realpath(a.una), a.out, a.seed, a.count,
                           os.path.realpath(a.z3) if a.z3 else None)
    if a.cmd == "gen":
        cmd_gen(a)
    elif a.cmd == "repro":
        cmd_repro(a)
    else:
        cmd_run(a, a.cmd)


if __name__ == "__main__":
    sys.exit(main())
