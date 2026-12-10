"""The hunt's run of family L, long-running loop forms (#2908, `hunt/families/loops.py`).

    python3 -B -m hunt loops --una PATH --out DIR [--seed 2908] [--count 20] [--workers 2]

It is not the release gate's fixed run (`gate.py`, seed 767), and it never changes it: family L is
in `LOOP_OPERATORS`, apart from the operators the gate runs, and has a seed of its own. It runs the
compiler, so it is heavy work, run in a machine slot. Four judges:

- **must-reject** (`una check --tier 0`), L1 to L4: a form a correct checker refuses that is
  accepted is a finding; a twin that is refused, or a refusal without one of the form's expected
  codes, is an error (the generator or the checker drifted).
- **the two-run oracle** (`oracle.py`), L3: what an observer below the varied secret sees must not
  depend on it, with the example probe and the native sample, as in the gate.
- **the accounting oracle**, L4: `una --json report` lists, in `information.policy_calls`, exactly
  the policy call sites the program writes, once each, and in `escapes.checked` as many `checked`
  as it writes (`spec/07 §5` rule 5, `spec/06 §6`). A missing or an extra site is a finding.
- **the verified run**, L5: the full check (`una check`, tier 1) refuses each guardless form with
  U5001 or U5002, and proves its guarded twin, whose run (`una run`) ends with exit 0 and never
  with U8001, the abort of a check a proof excluded. An accepted guardless form, or a twin's run
  that ends in U8001, is a finding.

**Known findings.** A finding whose form is pinned in `KNOWN`, with the open card that fixes it,
is reported apart and does not fail the run; a pinned form that no longer finds anything is an
error, so the pin is dropped when its fix lands. Any other finding fails the run.

**Canaries.** Each judge has one, which must be caught: a twin relabeled as must-reject (the
must-reject judge must call its acceptance a finding); a report with one site removed (the
accounting oracle must see it missing); a proven twin relabeled as guardless (the verified run
must call its proof a finding); and a public loop's stop count, its bound marked secret, printed
(the oracle must call it a leak).

**Floors.** Every form of every operator is in the run in both editions (`FORMS`, a unit test
checks it), and each judge compares at least its floor (`MIN_*`).
"""

import atexit
import io
import json
import os
import time
from collections import Counter

from . import drivers, native, oracle, sandbox
from .families import LOOP_OPERATORS
from .families import loops as family
from .gate import _sharded
from .program import MUST_ACCEPT, MUST_REJECT, OPEN, Program, derive_seed, write_manifest
from .una import Varied, header, join_decls

SEED = 2908
# Programs per form and edition: the run takes, for each form, the first seeds whose program has
# it, so every form is in the run however few programs it has. L4, whose forms are sets of
# positions, takes `COUNT` seeds per edition.
PER_FORM = 2
COUNT = 20
# How far the search for a form's seeds looks.
SEARCH = 2000
CHECK_TIMEOUT = 60
RUN_TIMEOUT = 20
# Parallel jobs; the command line's `--workers` sets it (2 on a loaded machine).
WORKERS = 2
# The floors of the judges: below one, the run fails, since a judge that compared less is blind.
MIN_REJECT_JUDGED = 150
MIN_ORACLE_COMPARED = 12
MIN_ACCOUNTED = 30
MIN_VERIFIED = 30
VERIFY_CODES = {"U5001", "U5002"}

# The findings of open cards, by operator and form (for L4, by the position of a site): reported
# apart, and an error when they no longer reproduce.
KNOWN = {
    ("L1", "skip-taken"): "#2847", ("L1", "stop-taken"): "#2847",
    ("L1", "ever-stop-on-stop"): "#2847", ("L1", "ever-host-stop"): "#2847",
    ("L1", "ever-stop-after"): "#2847",
    ("L2", "on-stop-start"): "#2848", ("L2", "via-diverges"): "#2844",
    ("L4", "on-stop"): "#2852", ("L4", "until-cond"): "#2852",
    ("L4", "checked until-cond"): "#2852",
}


def programs(seed=SEED, count=COUNT, per_form=PER_FORM):
    """Every program of the run, in a fixed order: for each operator with forms (`FORMS`) and each
    edition, the first `per_form` seeds whose program has each form; for L4, `count` seeds. A
    program's seed still comes from the campaign seed, its operator and its index alone
    (`derive_seed`), so `repro` rebuilds it."""
    out = []
    for op in sorted(LOOP_OPERATORS):
        for ed in family.EDITIONS:
            if op not in family.FORMS:
                out += [LOOP_OPERATORS[op](derive_seed(seed, op, i), ed) for i in range(count)]
                continue
            taken = Counter()
            for i in range(SEARCH):
                prog = LOOP_OPERATORS[op](derive_seed(seed, op, i), ed)
                if taken[form_of(prog)] < per_form:
                    taken[form_of(prog)] += 1
                    out.append(prog)
    return out


def form_of(prog):
    """The form of a program, without L1's loop kind."""
    if prog.op == "L1":
        return prog.variant.rsplit("-", 1)[0]
    return prog.variant


def _codes(verdict):
    return {c[0] for c in verdict.codes}


def judge_reject(prog, verdict):
    """must-reject's judgment of one program: ("finding" | "error" | "ok", why)."""
    if verdict.kind not in ("accepted", "rejected"):
        return "error", f"una check ends {verdict.kind}: {verdict.detail[:200]}"
    closed = prog.cls == MUST_REJECT or (prog.cls == OPEN and prog.expect)
    if closed and verdict.kind == "accepted":
        return "finding", f"accepted; a correct checker refuses it ({', '.join(prog.expect)})"
    if closed and not _codes(verdict) & set(prog.expect):
        return "error", (f"refused with {', '.join(sorted(_codes(verdict)))}, not "
                         f"{', '.join(prog.expect)}")
    if not closed and verdict.kind == "rejected":
        return "error", f"a twin is refused: {', '.join(sorted(_codes(verdict)))}"
    return "ok", ""


def judge_sites(prog, doc):
    """The accounting oracle on one report: the sites it misses and the sites it adds, each
    `[file, line, col, position]`, and the `checked` positions it does not count."""
    want = {tuple(s[:3]): s[3] for s in prog.sites.get("policy_calls", [])}
    listed = Counter((c["site"]["file"], c["site"]["start"]["line"], c["site"]["start"]["col"])
                     for c in (doc.get("information") or {}).get("policy_calls") or [])
    missing = [[*k, v] for k, v in sorted(want.items()) if listed[k] == 0]
    extra = [list(k) for k, n in sorted(listed.items()) if k not in want or n > 1]
    counted = sum(e.get("count", 0) for e in (doc.get("escapes") or {}).get("checked") or []
                  if e.get("module") == family.L4_MOD)
    written = prog.sites.get("checked", [])
    uncounted = []
    if counted < len(written):
        # The report counts by module, so which `checked` it missed is not known: the run names
        # every position that has one, ordered so a missing condition comes first.
        uncounted = sorted({s[3] for s in written}, key=lambda p: p != "until-cond")
    elif counted > len(written):
        extra.append(["checked", counted - len(written)])
    return missing, extra, uncounted


def report_doc(una, prog, root, timeout, plant=None):
    """`una --json report .` of `prog`, in a sandboxed run of its own; its document, or an error."""
    writable = sandbox.fresh_dir(root, "report-")
    try:
        pkg = prog.write(writable)
        r = sandbox.run([una, "--json", "report", "."], cwd=pkg, writable=writable,
                        timeout=timeout)
    finally:
        sandbox.remove_dir(writable, root)
    if r.timed_out or r.code != 0:
        return None, f"una report ends {'timeout' if r.timed_out else r.code}: {r.stderr[-200:]}"
    try:
        doc = json.loads(r.stdout)
    except ValueError:
        return None, "una report's output is not JSON"
    return (plant(doc) if plant else doc), None


def accounting(rows, una, root, timeout, out, build=None, plant=None):
    tally = Counter()
    for row in rows:
        prog = (build or drivers.rebuild)(row)
        result = {"name": prog.name, "op": prog.op, "edition": prog.edition,
                  "variant": prog.variant, "finding": False, "error": None}
        doc, why = report_doc(una, prog, root, timeout, plant)
        if doc is None:
            result["error"] = why
        else:
            missing, extra, uncounted = judge_sites(prog, doc)
            result.update(missing=missing, extra=extra, uncounted=uncounted,
                          finding=bool(missing or extra or uncounted))
        tally["error" if result["error"] else "finding" if result["finding"] else "clean"] += 1
        out.write(json.dumps(result, sort_keys=True) + "\n")
    return tally


def verify_one(una, prog, root, timeout):
    """The verified run of one L5 program: its full check's verdict, and its run's end when the
    check accepts it."""
    writable = sandbox.fresh_dir(root, "verify-")
    try:
        pkg = prog.write(writable)
        check = drivers.parse_check(sandbox.run([una, "--json", "check", "."], cwd=pkg,
                                                writable=writable, timeout=timeout,
                                                env_extra=native.RUN_ENV))
        run = None
        if check.kind == "accepted":
            r = sandbox.run([una, "--json", "run", ".", *oracle.RUN_LIMITS], cwd=pkg,
                            writable=writable, timeout=timeout, env_extra=native.RUN_ENV)
            run = {"code": r.code, "timed_out": r.timed_out,
                   "u8001": "U8001" in r.stdout or "U8001" in r.stderr}
    finally:
        sandbox.remove_dir(writable, root)
    return check, run


def judge_verified(prog, check, run):
    """("finding" | "error" | "ok", why) for one L5 program."""
    if check.kind not in ("accepted", "rejected"):
        return "error", f"una check ends {check.kind}: {check.detail[:200]}"
    if prog.cls == MUST_REJECT:
        if check.kind == "accepted":
            return "finding", "the full check proves a guardless form"
        if not _codes(check) & VERIFY_CODES:
            return "error", f"refused with {', '.join(sorted(_codes(check)))}, not U5001 or U5002"
        return "ok", ""
    if check.kind == "rejected":
        return "error", f"the full check refuses a guarded twin: {sorted(_codes(check))}"
    if run["u8001"]:
        return "finding", "a proven program's run ends with U8001"
    if run["timed_out"] or run["code"] != 0:
        return "error", f"a proven program's run ends {run}"
    return "ok", ""


def verified(rows, una, root, timeout, out, build=None):
    tally = Counter()
    for row in rows:
        prog = (build or drivers.rebuild)(row)
        check, run = verify_one(una, prog, root, timeout)
        verdict, why = judge_verified(prog, check, run)
        result = {"name": prog.name, "op": prog.op, "edition": prog.edition,
                  "variant": prog.variant, "class": prog.cls, "check": check.row(), "run": run,
                  "finding": verdict == "finding", "error": why if verdict == "error" else None,
                  "why": why}
        tally[verdict] += 1
        out.write(json.dumps(result, sort_keys=True) + "\n")
    return tally


def rejected(rows, una, root, timeout, out, build=None):
    tally = Counter()
    for row in rows:
        prog = (build or drivers.rebuild)(row)
        v = drivers.check(una, prog.write(root), root, timeout, prog)
        verdict, why = judge_reject(prog, v)
        result = dict(row, **v.row(), finding=verdict == "finding",
                      error=why if verdict == "error" else None, why=why)
        tally[verdict] += 1
        out.write(json.dumps(result, sort_keys=True) + "\n")
    return tally


def known_of(row):
    """The card of a finding pinned in `KNOWN`, or None. An L4 finding is known when every site
    it misses, and every `checked` it does not count, is at a pinned position."""
    if row["op"] == "L4":
        positions = [m[3] for m in row.get("missing", [])] + \
            ["checked " + p for p in row.get("uncounted", [])[:1]]
        cards = {KNOWN.get(("L4", p)) for p in positions}
        if row.get("extra") or not positions or None in cards:
            return None
        return ", ".join(sorted(cards))
    form = row["variant"].rsplit("-", 1)[0] if row["op"] == "L1" else row["variant"]
    return KNOWN.get((row["op"], form))


# The canaries.
def canary_reject():
    """An accepted twin (L1 `stop-revived`) relabeled must-reject: its acceptance is a finding."""
    for i in range(400):
        prog = family.l1(derive_seed(SEED, "canary-reject", i), "0.5")
        if prog.variant.startswith("stop-revived"):
            prog.cls, prog.expect, prog.op = MUST_REJECT, ["U2017"], "canary-reject"
            return prog
    raise AssertionError("no stop-revived form in 400 seeds")


def canary_verify():
    """A proven twin (L5 `until-div-guarded`) relabeled guardless: its proof is a finding."""
    for i in range(400):
        prog = family.l5(derive_seed(SEED, "canary-verify", i), "0.5")
        if prog.variant == "until-div-guarded":
            prog.cls, prog.expect, prog.op = MUST_REJECT, ["U5001"], "canary-verify"
            return prog
    raise AssertionError("no until-div-guarded form in 400 seeds")


def canary_accounting():
    """An L4 program with a policy call in a `for` body, the report's first site removed."""
    for i in range(400):
        prog = family.l4(derive_seed(SEED, "canary-accounting", i), "0.5")
        if prog.variant == "for-body":
            prog.op = "canary-accounting"
            return prog
    raise AssertionError("no for-body form in 400 seeds")


def drop_first_site(doc):
    calls = (doc.get("information") or {}).get("policy_calls") or []
    if calls:
        doc["information"]["policy_calls"] = calls[1:]
    return doc


def canary_oracle():
    """A public bound, which the manifest marks as secret, decides a loop's stop and the count is
    printed: the oracle must call it a leak."""
    v = Varied()
    lit = v.lit("Int", "secret", "3")
    text = join_decls(header(family.MOD), family.MAIN + "=\n"
                      f"  const n: Int = {lit}\n  var count = 0\n  for x in [1, 2, 3, 4, 5, 6]\n"
                      "    stop when x > n\n    count = count + 1\n"
                      '  @console.print("{count}")')
    files, vary = v.place(family._files("0.5", {family.MOD: text}, entry=True))
    return Program(op="canary-oracle", rule="the loop run's own canary", edition="0.5", seed=0,
                   cls=OPEN, files=files, vary=vary)


def _one(fn, prog, una, work):
    buf = io.StringIO()
    fn([dict(prog.manifest(), digest=prog.digest())], una, work, buf, lambda row: prog)
    return json.loads(buf.getvalue())


def run_canaries(una, shard):
    rows = {
        "canary-reject": _one(lambda r, u, w, b, f: rejected(r, u, w, CHECK_TIMEOUT, b, f),
                              canary_reject(), una, shard("canary-reject")),
        "canary-verify": _one(lambda r, u, w, b, f: verified(r, u, w, CHECK_TIMEOUT, b, f),
                              canary_verify(), una, shard("canary-verify")),
        "canary-accounting": _one(lambda r, u, w, b, f: accounting(r, u, w, CHECK_TIMEOUT, b, f,
                                                                   drop_first_site),
                                  canary_accounting(), una, shard("canary-accounting")),
        "canary-oracle": _one(lambda r, u, w, b, f: oracle.oracle(r, u, w, RUN_TIMEOUT, b, f),
                              canary_oracle(), una, shard("canary-oracle")),
    }
    return rows, canary_errors(rows)


def canary_errors(rows):
    """Each canary must be a finding and nothing else."""
    errors = []
    for name, row in sorted(rows.items()):
        if row.get("error") or not row.get("finding"):
            errors.append(f"{name}: not caught (finding {row.get('finding')}, error "
                          f"{row.get('error')!r})")
        elif name == "canary-accounting" and not row.get("missing"):
            errors.append(f"{name}: caught, but not as a missing site: {row}")
    return errors


def coverage_errors(progs):
    """Every form of every operator in both editions (L5's array forms in 0.5 alone)."""
    have = {(p.op, form_of(p), p.edition) for p in progs}
    errors = []
    for op, forms in sorted(family.FORMS.items()):
        for form in sorted(forms):
            for ed in family.EDITIONS:
                if op == "L5" and form in family.L5_ARRAY and ed != "0.5":
                    continue
                if (op, form, ed) not in have:
                    errors.append(f"coverage: {op} form {form} is not in the run in {ed}")
    positions = {s[3] for p in progs if p.op == "L4" for s in p.sites["policy_calls"]}
    errors += [f"coverage: L4 has no policy call in {p}" for p in family.L4_SITES
               if p not in positions]
    return errors


def floor_errors(reject_rows, oracle_rows, account_rows, verify_rows):
    errors = []
    for name, n, floor in (("must-reject", len(reject_rows), MIN_REJECT_JUDGED),
                           ("oracle", sum(r.get("compared", 0) > 0 for r in oracle_rows),
                            MIN_ORACLE_COMPARED),
                           ("accounting", sum(not r.get("error") for r in account_rows),
                            MIN_ACCOUNTED),
                           ("verified run", sum(not r.get("error") for r in verify_rows),
                            MIN_VERIFIED)):
        if n < floor:
            errors.append(f"floor: {name} judged {n} programs, under its floor of {floor}")
    return errors


def run(una, out_dir, seed=SEED, count=COUNT, z3=None, per_form=PER_FORM):
    """Runs family L. Writes OUT/manifest.jsonl, reject.jsonl, oracle.jsonl, accounting.jsonl,
    verified.jsonl, canaries.jsonl and summary.json, prints the summary, and returns 0 (PASS) or
    1 (FAIL)."""
    if os.path.exists(out_dir) and os.listdir(out_dir):
        raise SystemExit(f"hunt loops: {out_dir} is not empty; the run writes a fresh directory")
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
    progs = programs(seed, count, per_form)
    if len({p.name for p in progs}) != len(progs):
        raise SystemExit("two programs of the loop run share a name")
    write_manifest(os.path.join(root, "manifest.jsonl"), progs)
    rows = drivers.read_manifest(os.path.join(root, "manifest.jsonl"))
    work = os.path.join(root, "work")
    os.makedirs(work, exist_ok=True)

    def shard(k):
        path = os.path.join(work, f"part{k}")
        os.makedirs(path, exist_ok=True)
        return path

    def sharded(fn, part_rows):
        return _sharded(lambda part, buf, k: fn(part, buf, shard(f"{fn.__name__}{k}")),
                        part_rows, WORKERS)

    static = [r for r in rows if r.get("command", "check") == "check"]
    def reject_fn(part, buf, path):
        return rejected(part, una, path, CHECK_TIMEOUT, buf)
    reject_tally, reject_rows = sharded(reject_fn, static)

    def oracle_fn(part, buf, path):
        return oracle.oracle(part, una, path, RUN_TIMEOUT, buf, drivers.rebuild)
    oracle_tally, oracle_rows = sharded(oracle_fn, [r for r in rows if r.get("vary")])

    accepted_l4 = {r["name"] for r in reject_rows if r["op"] == "L4" and r["verdict"] == "accepted"}
    def accounting_fn(part, buf, path):
        return accounting(part, una, path, CHECK_TIMEOUT, buf)
    account_tally, account_rows = sharded(accounting_fn,
                                          [r for r in rows if r["name"] in accepted_l4])

    def verify_fn(part, buf, path):
        return verified(part, una, path, CHECK_TIMEOUT, buf)
    verify_tally, verify_rows = sharded(verify_fn,
                                        [r for r in rows if r.get("command") == "verify"])

    canary_rows, errors = run_canaries(una, shard)
    errors += coverage_errors(progs)
    errors += floor_errors(reject_rows, oracle_rows, account_rows, verify_rows)
    findings, known = [], Counter()
    for judge, judged in (("reject", reject_rows), ("oracle", oracle_rows),
                          ("accounting", account_rows), ("verified", verify_rows)):
        for r in judged:
            if r.get("error"):
                errors.append(f"{judge} {r['name']}: {str(r['error'])[:300]}")
            if not r.get("finding"):
                continue
            card = known_of(r) if judge in ("reject", "accounting") else None
            if card:
                known[(r["op"], r["variant"].rsplit("-", 1)[0] if r["op"] == "L1"
                       else r["variant"], card)] += 1
            else:
                findings.append(f"{judge} {r['name']}: {r.get('why') or r.get('missing') or r}")
    pinned_seen = {(op, form) for (op, form, _card) in known}
    pinned_seen |= {("L4", m[3]) for r in account_rows for m in r.get("missing", [])}
    pinned_seen |= {("L4", "checked " + p) for r in account_rows for p in r.get("uncounted", [])}
    # A pin is stale when its form, or for L4 its position, was in the run and found nothing.
    in_run = {(p.op, form_of(p)) for p in progs}
    in_run |= {("L4", s[3]) for p in progs if p.op == "L4" for s in p.sites["policy_calls"]}
    in_run |= {("L4", "checked " + s[3]) for p in progs if p.op == "L4"
               for s in p.sites["checked"]}
    for (op, form), card in sorted(KNOWN.items()):
        if (op, form) in in_run and (op, form) not in pinned_seen:
            errors.append(f"known: {op} {form} ({card}) no longer finds anything: drop its pin")

    for name, lines in (("reject.jsonl", reject_rows), ("oracle.jsonl", oracle_rows),
                        ("accounting.jsonl", account_rows), ("verified.jsonl", verify_rows),
                        ("canaries.jsonl", [dict(v, canary=k) for k, v in canary_rows.items()])):
        with open(os.path.join(root, name), "w", encoding="utf-8") as f:
            for line in lines:
                f.write(json.dumps(line, sort_keys=True) + "\n")
    summary = {
        "verdict": "FAIL" if errors or findings else "PASS",
        "seed": seed,
        "count": count,
        "programs": len(progs),
        "operators": dict(sorted(Counter(p.op for p in progs).items())),
        "reject": dict(sorted(reject_tally.items())),
        "oracle": dict(sorted(oracle_tally.items())),
        "oracle_compared": sum(r.get("compared", 0) for r in oracle_rows),
        "accounting": dict(sorted(account_tally.items())),
        "verified": dict(sorted(verify_tally.items())),
        "known": [f"{op} {form}: {n} ({card})" for (op, form, card), n in sorted(known.items())],
        "findings": findings,
        "errors": errors,
        "seconds": round(time.monotonic() - started, 1),
    }
    with open(os.path.join(root, "summary.json"), "w", encoding="utf-8") as f:
        json.dump(summary, f, indent=2, sort_keys=True)
        f.write("\n")
    print(json.dumps(summary, indent=2, sort_keys=True))
    return 0 if summary["verdict"] == "PASS" else 1
