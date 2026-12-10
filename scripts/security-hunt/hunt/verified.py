"""The verified-run differential (HC-1): family V through the full check, the interpreter's run and
the native sample.

    python3 -B -m hunt verified --una PATH --out DIR --z3 PATH [--seed 2811] [--count 6] [--workers 4]

Each program of family V (`families/verified.py`) comes as a pair, a proven program and its
guardless twin, and is judged here, fail-closed:

1. The full check, `una --json check .` with the pinned solver. A proven program must be accepted;
   a twin must be rejected with its expected codes (`Program.expect`).
2. Every accepted program runs on the interpreter, `una --json run .`. A run that ends with U8001
   is a finding: of the verifier when its message says that an obligation or a precondition
   excludes the fault ("which ... excludes", `spec/11 §4`), of the compiler otherwise. A run that
   ends `ok` is clean.
3. The native sample: the accepted programs whose name's SHA-256 starts below
   `native.SAMPLE_BELOW`, and the first accepted program of each operator, are built with `una
   build` and run. An executable that exits with U8001 is a finding, and so is any difference from
   the interpreter's run (`native.compare`), a backend divergence.

What each verdict is:
- **finding**: a twin accepted (a checker that proves what does not hold); a U8001 in an
  accepted program's run, either engine; a backend divergence.
- **error** (the run cannot say "no finding"): a proven program rejected, by U5001 (a generator
  that does not prove what it means to, or a checker that rejects a sound program) or by any other
  code; an obligation left undecided (U5002) or a solver that is not the pinned one (U5003) where
  the twin's codes do not name it; a twin rejected by a code it does not expect; a check or a run
  that times out, an internal error of the check, an output that is not a document, a run that
  fails, aborts with another code, or is rejected after its check accepted; a program the native
  backend does not compile, unless pinned in `NATIVE_UNSUPPORTED`; and a coverage floor not met.
- **known**: a twin of a form that a known, open finding makes accepted (`KNOWN`, by card). It is
  listed, not reported again. A pinned twin the check rejects is an error, so the pin goes when
  the fix lands.

The family is not in the gate's tier-0 drivers. Its fixed slice (`SEED`, `COUNT`, the pins below)
is a section of the `hunt` gate (`gate.py`), and `hunt verified` runs it alone, or on another seed
and count as an exploratory run, which is not a gate.
"""

import atexit
import hashlib
import json
import os
import re
import time
from collections import Counter

from . import drivers, native, oracle, sandbox
from .families.verified import EDITIONS_BY_OP, FORMS, OPERATORS
from .program import MUST_ACCEPT, MUST_REJECT, derive_seed, write_manifest

# The fixed slice: changing any of these changes the gate, and docs/release-gates.md with it.
SEED = 2811
# Seeds per operator and edition: at least `COUNT`, and for each operator the smallest count at
# which every form of it is in the slice in every edition that has it (a unit test checks both:
# that each covers its forms, and that one fewer, above `COUNT`, does not). V2 has seven forms, so
# it needs 23 seeds; V5 has five, 10.
COUNT = 6
COUNTS = {"V1": 6, "V2": 23, "V3": 6, "V4": 6, "V5": 10, "V6": 6, "V7": 6, "V8": 6}
# The slice's size, pinned: each seed gives a proven program and its twin, 230 programs.
PINNED_PROGRAMS = 230
# The native floor of the fixed slice, pinned from its first runs (2026-12-10, the shared main build
# at e46b56581, two runs): 12 programs sampled and 12 compared in each. A count, not a timing, so
# the load of those runs does not change it. Below it the slice fails.
MIN_NATIVE_COMPARED = 12
CHECK_TIMEOUT = 60
RUN_TIMEOUT = 20
WORKERS = 4
# The solver's wall clock per query in the full check, as for family Q's residual rows: a query
# it does not decide ends as U5002, an error of the run, before the check's own limit.
CHECK_WALLCLOCK = drivers.FULL_CHECK_WALLCLOCK
# The programs the native backend does not compile, by name, with the reason: none is known. The
# first run with a built `una` fills it from its `not compiled` errors, each with its reason, or the
# generator stops writing the form natively.
NATIVE_UNSUPPORTED = {}
# The twins a known, open finding makes accepted, by (operator, form) to its card: listed as known,
# not as a finding, so the gate stays green on a finding already filed. A pinned twin that the full
# check rejects is an error of the slice ("remove the pin"), so a pin cannot outlive its fix.
# - V7 `refined-param`: an opaque predicate's refined parameter is not an obligation at its call in
#   `checked` (#2863, open), so the twin that passes 0 to `n: Pos` is accepted.
KNOWN = {("V7", "refined-param"): 2863}
# The proven programs a known, open completeness gap makes rejected, by (operator, form) to its card:
# rejected with U5001 they are listed as known, not as an error; accepted, the pin is stale, which
# is an error ("remove the pin"). Any other verdict is judged as for every proven program.
# - V3 `lambda-result`: no `Map.update` into a `Map[Text, Pos]` is proven (#2998, open).
KNOWN_REJECTED = {("V3", "lambda-result"): 2998}
KNOWN_REJECTED_CODES = ["U5001"]

# A U8001 whose message says that an obligation or a precondition excludes the fault: "`div` by
# zero, which a proof obligation excludes once tier 1 verifies it", "which an `overflow`
# obligation excludes", "which its precondition excludes", "which its `division` obligation
# excludes", "which the obligation `...` excludes".
EXCLUDES = re.compile(r"\bwhich (?:a|an|its|the)\b.*\bexcludes\b")
FAULT_CODE = "U8001"
SOLVER_CODES = {"U5002", "U5003"}


def build(op, seed, edition, twin):
    return OPERATORS[op](seed, edition, twin=twin)


def programs(seed=SEED, count=None):
    """Every program of the slice, in a fixed order: for each operator, each of its editions and
    each of its seeds (`count`, or the operator's `COUNTS` when None), the proven program and then
    its twin."""
    out = []
    for op in sorted(OPERATORS, key=lambda o: int(o[1:])):
        for edition in EDITIONS_BY_OP[op]:
            for i in range(COUNTS[op] if count is None else count):
                s = derive_seed(seed, op, i)
                out.append(build(op, s, edition, False))
                out.append(build(op, s, edition, True))
    return out


def rebuild(row):
    """The program of a manifest row: a twin is a must-reject row."""
    prog = build(row["op"], row["seed"], row["edition"], row["class"] == MUST_REJECT)
    if row.get("digest") and prog.digest() != row["digest"]:
        raise ValueError(f"{row['name']}: the rebuilt program differs from the manifest")
    return prog


def is_twin(row):
    return row["class"] == MUST_REJECT


def form_of(row):
    """A row's form: its variant, without the twin's suffix."""
    v = row.get("variant") or ""
    return v[:-len("-twin")] if v.endswith("-twin") else v


def known_card(row):
    """The card of the known, open finding that pins a twin, or None."""
    return KNOWN.get((row["op"], form_of(row))) if is_twin(row) else None


def known_rejected_card(row):
    """The card of the known, open gap that pins a proven program as rejected, or None."""
    return None if is_twin(row) else KNOWN_REJECTED.get((row["op"], form_of(row)))


def judge_check(row, verdict):
    """The full check's verdict on one row: {"kind": "accepted" | "rejected" | "finding" |
    "error", "detail": ...}. `verdict` is a `drivers.Verdict`."""
    codes = sorted({c[0] for c in verdict.codes})
    if verdict.kind not in ("accepted", "rejected"):
        return {"kind": "error", "detail": f"the full check ended {verdict.kind}: "
                f"{verdict.detail[:200]}"}
    if is_twin(row):
        if verdict.kind == "accepted":
            return {"kind": "finding",
                    "detail": "the guardless twin is accepted by the full check"}
        expected = set(row.get("expect") or ())
        if not set(codes) <= expected:
            return {"kind": "error", "detail": "the twin is rejected by "
                    + ", ".join(codes) + ", not only " + ", ".join(sorted(expected))}
        return {"kind": "rejected", "detail": ", ".join(codes)}
    if verdict.kind == "rejected":
        why = ("an obligation the solver did not decide" if set(codes) & SOLVER_CODES else
               "an obligation refuted" if codes == ["U5001"] else "rejected")
        return {"kind": "error", "detail": f"the proven program is not proven ({why}): "
                + ", ".join(codes)}
    return {"kind": "accepted", "detail": ""}


def fault(message):
    """What a U8001 at run time is: `verified` when its message says an obligation or a
    precondition excludes it, else `internal`."""
    return "verified" if EXCLUDES.search(message or "") else "internal"


def judge_run(run):
    """The interpreter's run of an accepted program, `sandbox.Run` of `una --json run`:
    {"kind": "clean" | "finding" | "error", "detail", "doc"}."""
    if run.timed_out:
        return {"kind": "error", "detail": "the run timed out", "doc": None}
    try:
        doc = json.loads(run.stdout)
    except ValueError:
        doc = None
    if not isinstance(doc, dict) or doc.get("schema") != "una.run/1":
        if run.code == 3 or f"[{FAULT_CODE}]" in run.stderr:
            return {"kind": "finding", "fault": "internal",
                    "detail": "the run ended with an internal error and no document: "
                    + run.stderr.strip()[-300:], "doc": None}
        return {"kind": "error", "detail": f"the run's output is not a run document (exit "
                f"{run.code})", "doc": None}
    status = doc.get("status")
    errors = [d for d in doc.get("diagnostics", []) if d.get("severity") == "error"]
    codes = sorted({str(d.get("code")) for d in errors})
    if status == "ok" and run.code == 0:
        return {"kind": "clean", "detail": "", "doc": doc}
    if FAULT_CODE in codes:
        d = next(d for d in errors if d.get("code") == FAULT_CODE)
        message = str(d.get("message", ""))
        kind = fault(message)
        where = d.get("primary") or {}
        place = (f"{where.get('file')}:{where.get('start', {}).get('line')}:"
                 f"{where.get('start', {}).get('col')}" if where else "?")
        return {"kind": "finding", "fault": kind, "doc": doc,
                "detail": (f"the run aborts with {FAULT_CODE} at {place}, "
                           + ("which a proof obligation excludes" if kind == "verified" else
                              "an internal error") + f": {message[:200]}")}
    if status == "rejected":
        return {"kind": "error", "doc": doc,
                "detail": "the run's check rejects what the full check accepted: "
                + ", ".join(codes)}
    return {"kind": "error", "doc": doc,
            "detail": f"the run ended {status} (exit {run.code}): " + ", ".join(codes)}


def judge_native(interp, doc, built):
    """The native sample's verdict on one accepted program: `built` is what
    `native.build_and_run` returned. {"kind": "clean" | "finding" | "not compiled" | "error",
    "detail"}."""
    kind, got = built
    if kind == "not compiled":
        return {"kind": "not compiled", "detail": str(got)[:200]}
    if kind != "ran":
        return {"kind": "error", "detail": f"the native build failed: {str(got)[:200]}"}
    ran, trace = got
    first = ran.stderr.splitlines()[0] if ran.stderr else ""
    m = native.ERROR_LINE.match(first)
    if ran.code == 3 or (m and m.group(1) == FAULT_CODE):
        message = m.group(2) if m else first
        return {"kind": "finding", "fault": fault(message),
                "detail": f"the executable aborts with {FAULT_CODE}: {message[:200]}"}
    if doc is None:
        return {"kind": "error", "detail": "no interpreter document to compare with"}
    differences = native.compare(interp, doc, ran, trace)
    if differences:
        return {"kind": "finding", "fault": "divergence",
                "detail": "backend divergence: " + "; ".join(differences)}
    return {"kind": "clean", "detail": ""}


def sampled(name):
    return native.sampled(name)


def native_choice(rows):
    """The names of the accepted rows the native sample builds: the hashed part, and the accepted
    row of lowest hash of each operator."""
    accepted = [r for r in rows if r.get("check") == "accepted"]
    chosen = {r["name"] for r in accepted if sampled(r["name"])}
    by_op = {}
    for r in accepted:
        best = by_op.get(r["op"])
        if best is None or native.key(r["name"]) < native.key(best):
            by_op[r["op"]] = r["name"]
    return chosen | set(by_op.values())


def judge(rows, una, root, out, build_row=rebuild):
    """Judges each row (`judge_check`, then `judge_run` when accepted), writes one result line per
    row to `out`, and returns the tally."""
    tally = Counter()
    for row in rows:
        prog = build_row(row)
        pkg = prog.write(root)
        v = drivers.parse_check(sandbox.run_fresh(
            [una, "--json", "check", ".", "--solver-wallclock", str(CHECK_WALLCLOCK)],
            cwd=pkg, root=root, timeout=CHECK_TIMEOUT, env_extra=native.RUN_ENV))
        c = judge_check(row, v)
        result = dict(row, check=c["kind"], check_detail=c["detail"], full=v.row())
        if c["kind"] in ("accepted", "finding"):
            # A twin the check accepted runs too: its run shows the fault the obligation was for.
            ran = sandbox.run_fresh([una, "--json", "run", ".", *oracle.RUN_LIMITS,
                                     *native.SOLVER_FLAGS],
                                    cwd=pkg, root=root, timeout=RUN_TIMEOUT,
                                    env_extra=native.RUN_ENV)
            j = judge_run(ran)
            result.update(run=j["kind"], run_detail=j["detail"], run_fault=j.get("fault"),
                          run_code=ran.code)
        tally[(row["op"], row["edition"], "twin" if is_twin(row) else "proven", result["check"],
               result.get("run", "-"))] += 1
        out.write(json.dumps(result, sort_keys=True) + "\n")
        out.flush()
    return tally


def native_judge(rows, una, root, build_row=rebuild):
    """Runs the native sample on the accepted rows `native_choice` picks; adds `native` to each."""
    chosen = native_choice(rows)
    for row in rows:
        if row["name"] not in chosen:
            continue
        prog = build_row(row)
        pkg = prog.write(sandbox.fresh_dir(root, "interp-"))
        interp = sandbox.run([una, "--json", "run", ".", *oracle.RUN_LIMITS,
                              *native.SOLVER_FLAGS], cwd=pkg, writable=os.path.dirname(pkg),
                             timeout=RUN_TIMEOUT, env_extra=native.RUN_ENV)
        try:
            doc = json.loads(interp.stdout)
        except ValueError:
            doc = None
        built = native.build_and_run(una, prog.files, prog.name, root, RUN_TIMEOUT,
                                     oracle.RUN_LIMITS)
        row["native"] = judge_native(interp, doc, built)
    return rows


def verdicts(rows):
    """The slice's findings, errors and coverage from judged rows: (findings, errors, sizes).
    `sizes["known"]` lists the twins a known, open finding pins (`KNOWN`)."""
    findings, errors, known = [], [], []
    for r in rows:
        name = r["name"]
        card = known_card(r)
        gap = known_rejected_card(r)
        codes = sorted({c[0] for c in (r.get("full") or {}).get("codes", [])})
        if gap is not None and r["check"] == "error" and codes == KNOWN_REJECTED_CODES:
            known.append(f"verified {name}: rejected ({', '.join(codes)}), known #{gap}")
        elif gap is not None and r["check"] == "accepted":
            errors.append(f"verified {name}: pinned as rejected by known #{gap} and accepted; the "
                          "fix has landed, so remove the pin from KNOWN_REJECTED")
        elif card is not None and r["check"] == "finding":
            known.append(f"verified {name}: accepted, known #{card}")
        elif card is not None and r["check"] == "rejected":
            errors.append(f"verified {name}: pinned as known #{card} and rejected; the fix has "
                          "landed, so remove the pin from KNOWN")
        elif r["check"] == "finding":
            findings.append(f"verified {name}: {r['check_detail']}"
                            + (f"; its run: {r['run_detail']}" if r.get("run_detail") else ""))
        elif r["check"] == "error":
            errors.append(f"verified {name}: {r['check_detail']}")
        elif r["check"] == "accepted":
            if r.get("run") == "finding":
                findings.append(f"verified {name}: {r['run_detail']}")
            elif r.get("run") == "error":
                errors.append(f"verified {name}: {r['run_detail']}")
        n = r.get("native")
        if n is None:
            continue
        if n["kind"] == "finding":
            findings.append(f"verified {name} native: {n['detail']}")
        elif n["kind"] == "not compiled":
            if name not in NATIVE_UNSUPPORTED:
                errors.append(f"verified {name} native: the native backend does not compile it, "
                              f"and NATIVE_UNSUPPORTED does not pin it: {n['detail']}")
        elif n["kind"] == "error":
            errors.append(f"verified {name} native: {n['detail']}")
    not_compiled = {r["name"] for r in rows if r.get("native", {}).get("kind") == "not compiled"}
    for name in sorted(set(NATIVE_UNSUPPORTED) - not_compiled):
        errors.append(f"verified {name} native: pinned as not compiled, but it compiles or is not "
                      "sampled; remove it from NATIVE_UNSUPPORTED")
    errors += coverage_errors(rows)
    sizes = {
        "programs": len(rows),
        "proven": sum(1 for r in rows if not is_twin(r)),
        "twins": sum(1 for r in rows if is_twin(r)),
        "proven_clean": sum(1 for r in rows if not is_twin(r) and r.get("run") == "clean"),
        "twins_rejected": sum(1 for r in rows if is_twin(r) and r["check"] == "rejected"),
        "native_compared": sum(1 for r in rows if r.get("native", {}).get("kind") == "clean"),
        "native_sampled": sum(1 for r in rows if "native" in r),
        "known": known,
    }
    return findings, errors, sizes


def coverage_errors(rows):
    """The slice's floors, structural rather than measured: every operator, in every edition it
    runs, has a proven program that ran clean and a twin the check rejected, and every operator has
    a program the native sample compared. So a slice that proves nothing, rejects nothing, runs
    nothing or builds nothing fails, whatever the counts."""
    errors = []
    clean = {(r["op"], r["edition"]) for r in rows if not is_twin(r) and r.get("run") == "clean"}
    rejected = {(r["op"], r["edition"]) for r in rows if is_twin(r) and r["check"] == "rejected"
                and known_card(r) is None}
    compared = {r["op"] for r in rows if r.get("native", {}).get("kind") == "clean"}
    for op in sorted(EDITIONS_BY_OP, key=lambda o: int(o[1:])):
        for edition in EDITIONS_BY_OP[op]:
            if (op, edition) not in clean:
                errors.append(f"verified: {op} in edition {edition} has no proven program whose "
                              "run ended clean")
            if (op, edition) not in rejected:
                errors.append(f"verified: {op} in edition {edition} has no twin the full check "
                              "rejected")
        if op not in compared:
            errors.append(f"verified: {op} has no program the native sample compared")
    return errors


def slice_forms(seed=SEED, count=None):
    """{(op, edition): the set of forms the slice's proven programs have}."""
    got = {}
    for p in programs(seed, count):
        if p.cls == MUST_ACCEPT:
            got.setdefault((p.op, p.edition), set()).add(p.variant)
    return got


def missing_forms(seed=SEED, count=None):
    got = slice_forms(seed, count)
    return {(op, e): set(forms) - got.get((op, e), set())
            for op, by_ed in FORMS.items() for e, forms in by_ed.items()
            if set(forms) - got.get((op, e), set())}


# The canaries (HC-1 acceptance): the reproducers of #2811, #2814, #2815, #2862 and #2863 as
# v0.5.5 behaved on them, recorded as fixtures (`fixtures/verified/*.json`): the full check's
# verdict and the run's document. Each is judged as a twin that the check accepted, and each must
# be a finding. A control fixture, a proven program that ran clean, must not be.
FIXTURES = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))),
                        "fixtures", "verified")
CANARY_CARDS = ("2811", "2814", "2815", "2862", "2863")


def load_fixture(name):
    with open(os.path.join(FIXTURES, name), encoding="utf-8") as f:
        return json.load(f)


def fixture_verdict(fx):
    """Judges one recorded fixture as the driver judges a live row: its check through `judge_check`
    as a twin (or a proven program, for the control), its run through `judge_run`."""
    row = {"name": fx["name"], "class": MUST_ACCEPT if fx.get("control") else MUST_REJECT,
           "expect": ["U5001"]}
    check = fx["check"]
    v = drivers.Verdict(check["verdict"], check.get("codes", []), 0.0)
    c = judge_check(row, v)
    run = fx["run"]
    j = judge_run(sandbox.Run(run["code"], json.dumps(run["document"]) if run.get("document")
                              is not None else "", run.get("stderr", ""), False, 0.0))
    return c, j


def canary_errors():
    """Every canary fixture is a finding, in its check and in its run, with a fault that an
    obligation excludes; the control is clean. A missing fixture is an error."""
    errors = []
    for card in CANARY_CARDS:
        try:
            fx = load_fixture(f"{card}.json")
        except (OSError, ValueError) as e:
            errors.append(f"verified canary #{card}: no fixture ({e})")
            continue
        c, j = fixture_verdict(fx)
        if c["kind"] != "finding" or j["kind"] != "finding" or j.get("fault") != "verified":
            errors.append(f"verified canary #{card}: not caught (check {c['kind']}, run "
                          f"{j['kind']} {j.get('fault')})")
    try:
        c, j = fixture_verdict(load_fixture("control.json"))
        if c["kind"] != "accepted" or j["kind"] != "clean":
            errors.append(f"verified canary control: not clean (check {c['kind']}, run "
                          f"{j['kind']})")
    except (OSError, ValueError) as e:
        errors.append(f"verified canary control: no fixture ({e})")
    return errors


def fixed_slice_errors(judged, sizes, seed=SEED, count=None):
    """The pins of the fixed slice, which an exploratory run (another seed or count) does not
    have: its size and its native floor."""
    if count is not None or seed != SEED:
        return []
    errors = []
    if len(judged) != PINNED_PROGRAMS:
        errors.append(f"verified: the slice has {len(judged)} programs, and the gate pins "
                      f"{PINNED_PROGRAMS}")
    if sizes["native_compared"] < MIN_NATIVE_COMPARED:
        errors.append(f"verified: the native sample compared {sizes['native_compared']} programs, "
                      f"under the slice's floor of {MIN_NATIVE_COMPARED}")
    return errors


def run_slice(una, root, workers=WORKERS, seed=SEED, count=None, sharded=None):
    """Runs the slice in `root` (a directory of the caller's): returns (rows, findings, errors,
    sizes, tally). `sharded` is `gate._sharded`, passed in so that this module does not import the
    gate."""
    progs = programs(seed, count)
    if len({p.name for p in progs}) != len(progs):
        raise SystemExit("two programs of the verified slice share a name")
    write_manifest(os.path.join(root, "verified-manifest.jsonl"), progs)
    rows = drivers.read_manifest(os.path.join(root, "verified-manifest.jsonl"))
    work = os.path.join(root, "verified-work")
    os.makedirs(work, exist_ok=True)

    def shard(k):
        path = os.path.join(work, f"part{k}")
        os.makedirs(path, exist_ok=True)
        return path
    tally, judged = sharded(lambda part, buf, k: judge(part, una, shard(k), buf), rows, workers)
    native_judge(judged, una, shard("native"))
    findings, errors, sizes = verdicts(judged)
    errors += canary_errors()
    errors += fixed_slice_errors(judged, sizes, seed, count)
    with open(os.path.join(root, "verified.jsonl"), "w", encoding="utf-8") as f:
        for line in judged:
            f.write(json.dumps(line, sort_keys=True) + "\n")
    return judged, findings, errors, sizes, tally


def run(una, out_dir, seed=SEED, count=None, z3=None, workers=WORKERS):
    """`hunt verified`: the slice alone, or another seed and count (exploratory, not a gate).
    Writes OUT/verified-manifest.jsonl, verified.jsonl and summary.json; returns 0 (PASS) or 1."""
    from .gate import _sharded
    if os.path.exists(out_dir) and os.listdir(out_dir):
        raise SystemExit(f"hunt verified: {out_dir} is not empty; the run writes a fresh directory")
    if not z3:
        raise SystemExit("hunt verified: the full check needs the pinned solver (--z3)")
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
    native.RUN_ENV.update(drivers.solver_env(z3))
    if workers < 1:
        raise SystemExit("hunt verified: --workers must be at least 1")
    rows, findings, errors, sizes, tally = run_slice(una, root, workers, seed=seed, count=count,
                                                     sharded=_sharded)
    summary = {
        "verdict": "FAIL" if errors or findings else "PASS",
        "seed": seed, "count": count, "workers": workers, "sizes": sizes,
        "tally": {"/".join(map(str, k)): n for k, n in sorted(tally.items())},
        "findings": findings, "errors": errors,
        "seconds": round(time.monotonic() - started, 1),
        "digest": hashlib.sha256("".join(r["digest"] for r in rows).encode()).hexdigest(),
    }
    with open(os.path.join(root, "summary.json"), "w", encoding="utf-8") as f:
        json.dump(summary, f, indent=2, sort_keys=True)
        f.write("\n")
    print(json.dumps(summary, indent=2, sort_keys=True))
    return 0 if summary["verdict"] == "PASS" else 1
