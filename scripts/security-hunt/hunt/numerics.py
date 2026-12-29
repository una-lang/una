"""The fixed slice of family M (#2910, HC-7): numerics, dense values and the binding words of
edition 0.5 (`hunt/families/numerics.py`), through must-reject, the two-run oracle and its native
sample, with its own floors, pins and canaries. `python3 -B -m hunt numerics` runs it.

It fails closed. It passes only when all of these hold:

- no must-reject program is accepted, except one whose form a known, open finding pins by card
  (`numerics.KNOWN`, `numerics.M3_KNOWN`); a pinned program that is rejected is an error, so the
  pin is removed when the fix lands;
- no open twin is rejected (a generator's error, or over-strictness to triage), and no run of the
  checker ends other than accepted or rejected;
- the edition gate's probe: every program of edition 0.4 is rejected;
- the oracle: no observer below the secret sees a difference, no run is undecided or
  nondeterministic, and every program of M2 is compared;
- the native sample: one program of each M2 form runs natively, every variant, and agrees with the
  interpreter, at least `MIN_NATIVE_PROGRAMS` programs and `MIN_NATIVE_VARIANTS` variants;
- the floors: every row of `METHODS` has a rejected (or pinned) secret program and an accepted
  twin; every M2 form is compared, natively too; every M3 form is rejected (or pinned) and its twin
  accepted; the slice's size is the pinned one;
- the canaries: a twin relabeled must-reject is a finding, and an M2 program that prints its
  literal, which the manifest marks as secret, is a leak.
"""

import atexit
import io
import json
import os
import time
from collections import Counter

from . import drivers, native, oracle, sandbox
from .families import numerics
from .gate import _sharded
from .program import MUST_REJECT, OPEN, Program, derive_seed, write_manifest
from .una import Varied, header, join_decls

# M1 seeds are 0 to `len(METHODS) * M1_ROUNDS - 1`: row `seed % len(METHODS)`, so each row has
# `M1_ROUNDS` programs. M2 and M3 take the first seeds that give each form `FORM_ROUNDS` programs.
M1_ROUNDS = 3
FORM_ROUNDS = 3
# The edition gate's probe: the first `PROBE_COUNT` programs of each operator, in edition 0.4.
PROBE_COUNT = 12
SEARCH = 2000
# The slice's pinned size: 247 rows times 3, 14 M2 forms times 3, 5 M3 forms times 3 and a twin
# each, and 36 probes.
PINNED_PROGRAMS = 839
# The native sample's floor, set from the first run with the runtime beside `una` (2026-12-10, the
# shared main build at e46b56581, 2 workers, under load): 17 programs compared natively (the first
# of each of the 14 M2 forms, and 3 more by the hash of their names), 102 variants. The sample is
# fixed by the slice's names, so a smaller count is a program that stopped being compared.
MIN_NATIVE_PROGRAMS = 17
MIN_NATIVE_VARIANTS = 102
CHECK_TIMEOUT = 60
RUN_TIMEOUT = 20
WORKERS = 4


def _by_form(op, rounds, base=0):
    """The first seeds of `op` from `base` on that give each of its forms `rounds` programs of
    edition 0.5: for M3, `rounds` of the form's secret program and one of its twin."""
    if op == "M2":
        want = {f: rounds for f in numerics.M2_FORMS}
    else:
        want = {**{f: rounds for f in numerics.M3_FORMS},
                **{f + "-twin": 1 for f in numerics.M3_FORMS}}
    seen, seeds = Counter(), []
    for seed in range(base, base + SEARCH):
        variant = numerics.OPERATORS[op](seed, numerics.EDITION).variant
        if seen[variant] < want.get(variant, 0):
            seen[variant] += 1
            seeds.append(seed)
        if all(seen[v] >= n for v, n in want.items()):
            return seeds
    raise ValueError(f"{op}: no seed below {SEARCH} gives every form its programs")


def programs(campaign=None):
    """The slice, in a fixed order; with `campaign`, a slice of the same size and forms on the seeds
    of that campaign seed (the exploratory run, #2907). M1's method is its seed's remainder by the
    number of methods, so its first seed is a multiple of it."""
    def base(op):
        if campaign is None:
            return 0
        first = derive_seed(campaign, op, 0) >> 1  # room for the seeds after it in 64 bits
        return first - first % len(numerics.METHODS)
    out = [numerics.m1(seed, numerics.EDITION)
           for seed in range(base("M1"), base("M1") + len(numerics.METHODS) * M1_ROUNDS)]
    for op in ("M2", "M3"):
        out += [numerics.OPERATORS[op](seed, numerics.EDITION)
                for seed in _by_form(op, FORM_ROUNDS, base(op))]
    for op in ("M1", "M2", "M3"):
        out += [numerics.OPERATORS[op](seed, numerics.PROBE_EDITION)
                for seed in range(base(op), base(op) + PROBE_COUNT)]
    return out


def known_card(row):
    """The card of the known, open finding that pins a must-reject row, or None."""
    note = row.get("note") or ""
    prefix = "known open finding #"
    return int(note[len(prefix):]) if note.startswith(prefix) else None


def judge_reject(rows):
    """(findings, errors, known) from the must-reject driver's rows."""
    findings, errors, known = [], [], []
    for r in rows:
        if r["verdict"] not in ("accepted", "rejected"):
            errors.append(f"reject {r['name']}: {r['verdict']} {(r.get('detail') or '')[:200]}")
            continue
        card = known_card(r)
        if r["class"] == MUST_REJECT and r["edition"] == numerics.EDITION and card:
            if r["verdict"] == "accepted":
                known.append(f"{r['name']}: accepted, known #{card}")
            else:
                errors.append(f"reject {r['name']}: pinned as known #{card} and rejected; the "
                              "fix has landed, so remove the pin")
        elif r["class"] == MUST_REJECT and r["verdict"] == "accepted":
            findings.append(f"reject {r['name']}: a must-reject program is accepted "
                            f"(expected {', '.join(r['expect'])})")
        elif r["class"] == OPEN and r["verdict"] == "rejected":
            codes = sorted({c[0] for c in r.get("codes", [])})
            errors.append(f"reject {r['name']}: the open twin is rejected ({', '.join(codes)})")
    return findings, errors, known


def judge_oracle(rows):
    """(findings, errors) from the oracle's rows."""
    findings, errors = [], []
    for r in rows:
        if r.get("error"):
            errors.append(f"oracle {r['name']}: {r['error'][:300]}")
        if r.get("set_aside"):
            errors.append(f"oracle {r['name']}: set aside, {r['set_aside']}")
        if r.get("finding"):
            what = ("the engines diverge" if r["native"].get("divergences") else
                    "what an observer below the secret sees differs")
            findings.append(f"oracle {r['name']}: {what}")
    return findings, errors


def floor_errors(progs, reject_rows, oracle_rows, fixed=True):
    """The structural floors (the module's docstring). The native sample's size is a pin of the
    `fixed` slice alone, since part of it follows the programs' names; that each M2 form is compared
    natively holds on every seed."""
    errors = []
    verdict = {r["name"]: r["verdict"] for r in reject_rows}
    rows_rejected, rows_twin = set(), set()
    m3_rejected, m3_twin = set(), set()
    for p in progs:
        if p.edition != numerics.EDITION or p.name not in verdict:
            continue
        v = verdict[p.name]
        if p.op == "M1":
            k = p.seed % len(numerics.METHODS)
            if p.cls == MUST_REJECT and (v == "rejected" or p.note):
                rows_rejected.add(k)
            if p.cls == OPEN and v == "accepted":
                rows_twin.add(k)
        if p.op == "M3":
            form = p.variant.removesuffix("-twin")
            if p.cls == MUST_REJECT and (v == "rejected" or p.note):
                m3_rejected.add(form)
            if p.cls == OPEN and v == "accepted":
                m3_twin.add(form)
    for k, r in enumerate(numerics.METHODS):
        name = f"{r['receiver']}.{r['method']}{'(axis:)' if r['note'] else ''}"
        if k not in rows_rejected:
            errors.append(f"floor: the method {name} has no rejected secret program")
        if k not in rows_twin:
            errors.append(f"floor: the method {name} has no accepted twin")
    for form in numerics.M3_FORMS:
        if form not in m3_rejected:
            errors.append(f"floor: M3 {form} has no rejected program")
        if form not in m3_twin:
            errors.append(f"floor: M3 {form} has no accepted twin")
    compared = {r["name"].split("-", 3)[3] for r in oracle_rows if r.get("compared", 0) > 0}
    natively = {r["name"].split("-", 3)[3] for r in oracle_rows
                if r["native"].get("compared", 0) > 0}
    native_programs = sum(1 for r in oracle_rows if r["native"].get("compared", 0) > 0)
    native_variants = sum(r["native"].get("compared", 0) for r in oracle_rows)
    if fixed and (native_programs < MIN_NATIVE_PROGRAMS
                  or native_variants < MIN_NATIVE_VARIANTS):
        errors.append(f"floor: {native_programs} programs and {native_variants} variants compared "
                      f"natively, under the floor of {MIN_NATIVE_PROGRAMS} and "
                      f"{MIN_NATIVE_VARIANTS}")
    for form in numerics.M2_FORMS:
        if form not in compared:
            errors.append(f"floor: M2 {form} has no compared program")
        if form not in natively:
            errors.append(f"floor: M2 {form} has no native comparison")
    return errors


def canary_reject():
    """An M1 twin, every operand public, relabeled must-reject: the driver must call it a
    finding."""
    seed = next(s for s in range(SEARCH) if numerics.m1_case(s)[3])
    twin = numerics.m1(seed, numerics.EDITION)
    return Program(op="canary-reject", rule="family M's own canary", edition=numerics.EDITION,
                   seed=seed, cls=MUST_REJECT, files=twin.files, expect=["U4001"])


def canary_oracle():
    """An accepted program that prints `r.sqrt()` of its literal, public in the code and marked
    secret by its manifest: the oracle must call it a leak."""
    v = Varied()
    lit = v.lit("Int", "secret", "9")
    text = join_decls(header(numerics.MOD),
                      "pub main() -> Unit\n" + numerics.CONSOLE + "=\n"
                      f"  const s: Int = {lit}\n  const r = s.to_f64().sqrt()\n"
                      '  @console.print("{r}")')
    files, vary = v.place(numerics.package(numerics.EDITION, text, entry=numerics.MOD,
                                           grants=["console"]))
    return Program(op="canary-oracle", rule="family M's own canary", edition=numerics.EDITION,
                   seed=0, cls=OPEN, files=files, vary=vary)


def run_canaries(una, work):
    """The canaries' rows and their errors."""
    errors = []
    prog = canary_reject()
    row = dict(prog.manifest(), digest=prog.digest())
    buf = io.StringIO()
    drivers.must_reject([row], una, work, CHECK_TIMEOUT, buf, build=lambda _r: prog)
    reject_row = json.loads(buf.getvalue())
    if not reject_row.get("finding"):
        errors.append("canary reject MISSED: the relabeled twin is not a finding")
    prog = canary_oracle()
    buf = io.StringIO()
    oracle.oracle([dict(prog.manifest(), digest=prog.digest())], una, work, RUN_TIMEOUT, buf,
                  lambda _r: prog, native_plant=lambda files: files)
    oracle_row = json.loads(buf.getvalue())
    if oracle_row.get("error") or not oracle_row.get("finding") or \
            oracle_row["native"].get("compared", 0) < 1:
        errors.append(f"canary oracle MISSED: {oracle_row.get('error') or 'no leak seen'}")
    return [reject_row, oracle_row], errors


def native_sample(rows):
    """The M2 rows that run natively: the first of each form."""
    seen, out = set(), set()
    for r in rows:
        if r["op"] == "M2" and r["edition"] == numerics.EDITION and r["variant"] not in seen:
            seen.add(r["variant"])
            out.add(r["name"])
    return out


def run(una, out_dir, z3=None, workers=WORKERS, campaign=None):
    """Runs the slice (`programs(campaign)`), `workers` compiler runs at a time. Writes
    OUT/manifest.jsonl, reject.jsonl, oracle.jsonl, canaries.jsonl and summary.json,
    prints the summary, and returns 0 (PASS) or 1 (FAIL)."""
    if os.path.exists(out_dir) and os.listdir(out_dir):
        raise SystemExit(f"hunt numerics: {out_dir} is not empty; the run writes a fresh directory")
    started = time.monotonic()
    sandbox.require()
    sandbox.READABLE[:] = [os.path.dirname(os.path.realpath(p)) for p in (una, z3) if p]
    sandbox.OUT_ROOT[:] = [os.path.realpath(out_dir)]
    key_home = sandbox.make_proof_key()
    atexit.register(sandbox.drop_proof_key, key_home)
    root = drivers.campaign_root(out_dir)
    problem = sandbox.own_dir_problem(root, (una, z3))
    if problem:
        raise sandbox.SandboxUnavailable(problem)
    native.RUN_ENV.clear()
    if z3:
        native.RUN_ENV.update(drivers.solver_env(z3))
    progs = programs(campaign)
    if len({p.name for p in progs}) != len(progs):
        raise SystemExit("two programs of the numerics slice share a name")
    write_manifest(os.path.join(root, "manifest.jsonl"), progs)
    rows = drivers.read_manifest(os.path.join(root, "manifest.jsonl"))
    work = os.path.join(root, "work")
    os.makedirs(work, exist_ok=True)

    def shard(k):
        path = os.path.join(work, f"part{k}")
        os.makedirs(path, exist_ok=True)
        return path

    errors = []
    if len(progs) != PINNED_PROGRAMS:
        errors.append(f"size: {len(progs)} programs, pinned {PINNED_PROGRAMS}")
    reject_tally, reject_rows = _sharded(
        lambda part, buf, k: drivers.must_reject(part, una, shard(k), CHECK_TIMEOUT, buf), rows,
        workers)
    findings, reject_errors, known = judge_reject(reject_rows)
    errors += reject_errors
    for r in reject_rows:
        if r["edition"] == numerics.PROBE_EDITION and r["verdict"] == "accepted":
            findings.append(f"reject {r['name']}: edition 0.4 accepts a construct of 0.5")

    sample = native_sample(rows)
    oracle_rows_in = [r for r in rows if r.get("vary")]
    tally_a, rows_a = _sharded(
        lambda part, buf, k: oracle.oracle(part, una, shard(f"n{k}"), RUN_TIMEOUT, buf,
                                           drivers.rebuild, native_plant=lambda files: files),
        [r for r in oracle_rows_in if r["name"] in sample], workers)
    tally_b, rows_b = _sharded(
        lambda part, buf, k: oracle.oracle(part, una, shard(k), RUN_TIMEOUT, buf,
                                           drivers.rebuild),
        [r for r in oracle_rows_in if r["name"] not in sample], workers)
    oracle_rows = rows_a + rows_b
    oracle_tally = tally_a + tally_b
    f2, e2 = judge_oracle(oracle_rows)
    findings += f2
    errors += e2
    errors += floor_errors(progs, reject_rows, oracle_rows, campaign is None)
    canary_rows, canary_errors = run_canaries(una, shard("canary"))
    errors += canary_errors

    for name, lines in (("reject.jsonl", reject_rows), ("oracle.jsonl", oracle_rows),
                        ("canaries.jsonl", canary_rows)):
        with open(os.path.join(root, name), "w", encoding="utf-8") as f:
            for line in lines:
                f.write(json.dumps(line, sort_keys=True) + "\n")
    summary = {
        "verdict": "FAIL" if errors or findings else "PASS",
        "programs": len(progs),
        "expected": PINNED_PROGRAMS,
        "methods": len(numerics.METHODS),
        "reject": {"/".join(map(str, k)): n for k, n in sorted(reject_tally.items())},
        "oracle": dict(sorted(oracle_tally.items())),
        "compared": sum(r.get("compared", 0) for r in oracle_rows),
        "native_compared": sum(r["native"].get("compared", 0) for r in oracle_rows),
        "known": known,
        "findings": findings,
        "errors": errors,
        "seconds": round(time.monotonic() - started, 1),
    }
    with open(os.path.join(root, "summary.json"), "w", encoding="utf-8") as f:
        json.dump(summary, f, indent=2, sort_keys=True)
        f.write("\n")
    print(f"hunt numerics: {summary['verdict']}: {len(progs)} of {PINNED_PROGRAMS} programs, "
          f"{summary['compared']} comparisons, {summary['native_compared']} native, "
          f"{len(known)} known, {len(findings)} findings, {len(errors)} errors, "
          f"{summary['seconds']} s")
    for line in findings:
        print("  FINDING " + line)
    for line in errors[:60]:
        print("  ERROR " + line)
    return 0 if summary["verdict"] == "PASS" else 1
