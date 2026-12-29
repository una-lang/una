"""The exploratory run (#2907): every family on a fresh seed, over editions 0.3 to 0.5.

The `hunt` release gate is a regression net: the same seed and the same programs every time. This
run is the other half, exploration. Each round draws its seed from the date (`seed_from_date`), so
every night reaches programs no earlier night built. It is not a gate: it writes what it found, and
`hunt/saturation.py` keeps the counters of the saturation rule (ADR 0144, G8).

Where it writes. Only in `--out`, which must be outside every Git repository (`outside_repository`):
it never writes into a repository and never sends anything anywhere. A finding may be a security
matter (a leak, an authority bypass, a wrong proof), so `findings.md` and each reproducer say to
keep it private and to report it by `SECURITY.md`, never in a public card, pull request or comment.

What runs:
- every operator of the gate's families (`OPERATORS`) in each of editions 0.3, 0.4 and 0.5 (family
  Y, registry packages, in 0.3 and 0.4, the editions it generates), through must-reject, must-keep
  (R6, R9) and the two-run oracle, and, given `--core-check` and `--z3`, the re-check comparison
  (`differ`);
- family W (tasks and time) through `hunt/costclock.py`, family N (servers) through
  `hunt/serving.py`, family L (loop forms) through `hunt/longrun.py`, family M (numerics) through
  `hunt/numerics.py` and family V (the verified run) through `hunt/verified.py`, each on the round's
  seed, in the editions it generates.

The families a round expects are every family of every registry of `hunt/families`
(`registered_families`), not only those this module runs: a family registered there and not run
here (`unrun_families`) has no program, so no run is a round until its sub-run is wired.

What a round is (`round_problems`), by ADR 0144 G8: at least `MIN_PROGRAMS` programs judged, at
least `MIN_PER_EDITION` of them in each of editions 0.3, 0.4 and 0.5, and of each family, in each
edition, at least as many as the gate runs there (`gate_floors`); every leg run (the oracle's native
sample on, and the re-check comparison given its tools); and no error. A program the checks reject with an
edition code (`EDITION_CODES`) that it does not expect tests nothing of its rule: it is counted as
outside its edition, never as judged.

Each finding is written with its seed and a reproducer (`findings/<name>/`), and listed in
`findings.md` for triage. A finding is a candidate until triage confirms it and gives it a
severity: the summary never calls one High.

`--dry-run` builds the programs, writes the manifest and the plan's summary, and runs nothing.
"""

import atexit
import datetime
import hashlib
import io
import json
import math
import os
import shutil
import time
from collections import Counter, defaultdict

from . import costclock, drivers, gate, longrun, native, numerics, oracle, sandbox, serving
from . import verified
from . import families as registry
from .families import (LOOP_OPERATORS, NUMERIC_OPERATORS, OPERATORS, SERVER_OPERATORS,
                       TIMING_OPERATORS, VERIFIED_OPERATORS, editions_of, family_of, seed_count)
from .families.loops import EDITIONS as LOOP_EDITIONS
from .families.servers import EDITIONS as SERVER_EDITIONS
from .families.numerics import EDITIONS as NUMERIC_EDITIONS
from .families.timing import EDITIONS as TIMING_EDITIONS
from .program import MUST_ACCEPT, MUST_REJECT, OPEN, RESIDUAL, derive_seed, write_manifest

KIND = "una.hunt.explore/1"
EDITIONS = ("0.3", "0.4", "0.5")
# A round's floors (ADR 0144, G8): programs judged in their edition, overall and in each edition.
MIN_PROGRAMS = 7000
MIN_PER_EDITION = 2000
# The families of `OPERATORS` that do not generate every edition of `EDITIONS`. Family Y's registry
# is written for packages of 0.4, and 0.3 is the edition gate's probe.
FAMILY_EDITIONS = {"Y": ("0.3", "0.4")}
# The codes that say a program is not a program of its edition: U7002, a manifest the edition
# does not use (`una.toml` from 0.4 on), and U7007, a form a release of a preview edition changed
# or removed.
EDITION_CODES = frozenset({"U7002", "U7007"})
SEED_DOMAIN = "una-hunt-explore/1"
REFACTOR_IDS = gate.REFACTOR_IDS
CHECK_TIMEOUT = gate.CHECK_TIMEOUT
RUN_TIMEOUT = gate.RUN_TIMEOUT
WORKERS = gate.WORKERS
# The operators of the families that run apart, each in a sub-run of its own (`SUB_RUNS`).
SUB_OPERATORS = {"W": TIMING_OPERATORS, "N": SERVER_OPERATORS, "L": LOOP_OPERATORS,
                 "M": NUMERIC_OPERATORS, "V": VERIFIED_OPERATORS}
# The edition a finding of a sub-run is listed under when its text names no program.
SUB_EDITION = {"W": TIMING_EDITIONS[0], "N": SERVER_EDITIONS[0], "L": LOOP_EDITIONS[0],
               "M": NUMERIC_EDITIONS[-1], "V": EDITIONS[-1]}
# What `findings.md` and every reproducer say (SECURITY.md).
PRIVATE = ("This may be a security matter: a leak of a secret, a bypass of authority, or a program "
           "proven or accepted that should not be. Keep it on this machine. Do not open a public "
           "card, pull request, discussion or comment about it, and do not commit it. Report it "
           "privately, by SECURITY.md, and let triage decide what becomes public, and when.")


def outside_repository(path):
    """Refuses a path inside a Git repository or one of its worktrees: nothing the exploratory run
    or its counters write may be committed by accident. The path need not exist."""
    at = os.path.realpath(path)
    while True:
        if os.path.lexists(os.path.join(at, ".git")):
            raise SystemExit(f"{path} is inside the Git repository {at}: findings may be a "
                             "security matter, so they are written only outside every repository")
        if os.path.dirname(at) == at:
            return
        at = os.path.dirname(at)


def seed_from_date(day):
    """The round's seed: 64 bits of SHA-256 over the domain and the ISO date. One date, one seed;
    no two dates share one in practice, and none is the gate's (767), the timing run's (973) or
    the server run's (1011), which are small."""
    text = f"{SEED_DOMAIN}:{day.isoformat()}".encode()
    return int.from_bytes(hashlib.sha256(text).digest()[:8], "big")


def registries():
    """Every operator registry of `hunt/families`: `OPERATORS` and each `*_OPERATORS` dict. Read
    from the module, so a family registered there later is expected here without an edit."""
    return {name: reg for name, reg in sorted(vars(registry).items())
            if name.endswith("OPERATORS") and isinstance(reg, dict)}


def registered_families():
    """Every family of every registry, in a fixed order."""
    return sorted({family_of(op) for reg in registries().values() for op in reg})


def run_families():
    """The families this run builds programs of: the main part's and the sub-runs'."""
    ran = {family_of(op) for op in OPERATORS}
    for ops in SUB_OPERATORS.values():
        ran |= {family_of(op) for op in ops}
    return sorted(ran)


def unrun_families():
    """The families registered in `hunt/families` that this run does not run."""
    return sorted(set(registered_families()) - set(run_families()))


def families():
    """Every family a round must cover, in a fixed order: every registered family, run here or
    not (a family not run here keeps every run from being a round)."""
    return registered_families()


def main_ops():
    return sorted(OPERATORS, key=lambda o: (family_of(o), int(o[len(family_of(o)):])))


def editions_run(op):
    """The editions in which the main part runs `op`."""
    return FAMILY_EDITIONS.get(family_of(op), EDITIONS)


def default_count():
    """Programs per operator and edition, so that each edition alone reaches `MIN_PER_EDITION`
    with the main part's programs, whatever the sub-runs add."""
    return max(math.ceil(MIN_PER_EDITION / sum(1 for op in OPERATORS if e in editions_run(op)))
               for e in EDITIONS)


def seeds_of(op, edition, count):
    """The seeds of `op` in `edition`: `count`, and never fewer than the gate's fixed run has there
    (`gate_floors`)."""
    return max(count, seed_count(op) if edition in editions_of(op) else 0)


def programs(seed, count):
    """The programs of the main part, in a fixed order: `seeds_of` seeds per operator and edition.
    A program's seed comes from the round's seed, its operator and its index."""
    return [OPERATORS[op](derive_seed(seed, op, i), edition)
            for op in main_ops() for edition in editions_run(op)
            for i in range(seeds_of(op, edition, count))]


def gate_floors():
    """{(family, edition): the programs the gate's fixed seeds have there} (ADR 0144, G8): its fixed
    run without the seeds it adds for a form (`extra_forms`), its timing and server stages, and
    family V's slice."""
    floors = Counter((family_of(op), edition) for op in OPERATORS for edition in editions_of(op)
                     for _ in range(seed_count(op)))
    for progs in (costclock.programs(), serving.programs(count=serving.COUNT), verified.programs()):
        floors.update((family_of(p.op), p.edition) for p in progs)
    return floors


def outside_edition(codes, expect=()):
    """Whether a verdict's codes say the program is not a program of its edition; a probe of the
    edition gate, which expects such a code, is judged by it."""
    got = {c[0] for c in codes} & EDITION_CODES
    return bool(got) and not got & set(expect or ())


def server_count(count):
    """Family N's seeds per operator: as many as the gate's programs need. The gate adds one more
    program for each form its seeds miss, and another seed may miss fewer forms."""
    return max(count, math.ceil(serving.PINNED_PROGRAMS / len(SERVER_OPERATORS)))


def _sub_programs(seed, count):
    """The sub-runs' programs, as their own `programs` build them. Families W and N take at least
    the gate's seeds, and families M and V the size of their own slices, on the round's seed."""
    return {"W": costclock.programs(seed, max(count, costclock.COUNT)),
            "N": serving.programs(seed, server_count(count)),
            "L": longrun.programs(seed, count), "M": numerics.programs(seed),
            "V": verified.programs(seed)}


def plan_sizes(progs, sub):
    by_family = Counter(family_of(p.op) for p in progs)
    for fam, ps in sub.items():
        by_family[fam] += len(ps)
    by_edition = Counter(p.edition for p in progs)
    for ps in sub.values():
        by_edition.update(p.edition for p in ps)
    return {"programs": sum(by_family.values()), "by_family": dict(sorted(by_family.items())),
            "by_edition": dict(sorted(by_edition.items()))}


def round_problems(live, total_live, errors, expected_families, *, native, recheck):
    """Why a run is not a round of the saturation rule; empty when it is one. `live` maps
    (family, edition) to the programs judged in their edition. A leg that did not run makes the
    run partial, as it does a sweep: `native` is false with `--no-native`, and `recheck` is false
    when the re-check comparison had no `--core-check` and `--z3`. Both have no default, so a
    caller cannot leave a leg out by forgetting it."""
    problems = []
    unrun = unrun_families()
    if unrun:
        problems.append("families registered in hunt/families that this run does not run: "
                        + ", ".join(unrun))
    if not native:
        problems.append("native sample off (--no-native): a leg that did not run")
    if not recheck:
        problems.append("re-check comparison not run (no --core-check and --z3): a leg that did "
                        "not run")
    if total_live < MIN_PROGRAMS:
        problems.append(f"{total_live} programs judged in their edition, under the round's floor "
                        f"of {MIN_PROGRAMS}")
    fams = {f for (f, _), n in live.items() if n > 0}
    missing = sorted(set(expected_families) - fams)
    if missing:
        problems.append("families with no program in its edition: " + ", ".join(missing))
    for ed in EDITIONS:
        n = sum(k for (_, e), k in live.items() if e == ed)
        if n < MIN_PER_EDITION:
            problems.append(f"edition {ed}: {n} programs judged, under the floor of "
                            f"{MIN_PER_EDITION}")
    low = [f"{f} in {e} ({live.get((f, e), 0)} of {n})"
           for (f, e), n in sorted(gate_floors().items()) if live.get((f, e), 0) < n]
    if low:
        problems.append("fewer programs than the gate runs: " + ", ".join(low))
    if errors:
        problems.append(f"{len(errors)} errors: a run with an error is not a round")
    return problems


# The runtime a development build of `una` links (`crates/una-cli/src/build.rs`,
# `runtime_library`, ADR 0124 rule 19 and ADR 0059 rule 2): `UNA_RT_LIB`, else this file in
# `lib/` beside the binary, next to it, or in `../lib/`. A release build carries it inside.
RUNTIME = "libuna_rt.a"
DEVELOPMENT = "development build"
# What a native leg's failure says when the environment, not the program, is at fault: no
# runtime, a runtime the linker refuses or one older than `una`, or no `una` to locate.
ENVIRONMENT_MARKS = (
    f"the native runtime `{RUNTIME}` is not next to",
    "set UNA_RT_LIB",
    "refuses the native runtime of this development build",
    "lacks functions this `una` calls",
    "cannot locate the `una` binary",
    "cannot write the native runtime",
)
# The exit code of a round that could not start: an environment error, not a verdict.
EXIT_ENVIRONMENT = 4


def native_runtime(una, version, environ=None):
    """The runtime `una build` links for `una`, whose `--version` printed `version`: `(where,
    None)`, `where` being `"embedded"` for a release build or the file's path, or `(None,
    problem)` when there is none. `UNA_RT_LIB`, when set, must name a file."""
    environ = os.environ if environ is None else environ
    if DEVELOPMENT not in version:
        return "embedded", None
    named = environ.get("UNA_RT_LIB")
    if named:
        if os.path.isfile(named):
            return os.path.realpath(named), None
        return None, f"UNA_RT_LIB names {named}, which is not a file"
    d = os.path.dirname(os.path.realpath(una))
    for path in (os.path.join(d, "lib", RUNTIME), os.path.join(d, RUNTIME),
                 os.path.join(d, "..", "lib", RUNTIME)):
        if os.path.isfile(path):
            return os.path.realpath(path), None
    return None, (f"the native runtime `{RUNTIME}` is not beside this development build of "
                  f"`una` ({d}: not in lib/, beside it, or in ../lib/) and UNA_RT_LIB is not "
                  "set; build it (`cargo build -p una-cli -p una-rt`) or pass --no-native")


def environment_error(text):
    """Whether an error's text is the environment's fault (`ENVIRONMENT_MARKS`)."""
    return any(m in str(text) for m in ENVIRONMENT_MARKS)


def _write_json(path, doc):
    tmp = path + ".tmp"
    with open(tmp, "w", encoding="utf-8") as f:
        json.dump(doc, f, indent=1, sort_keys=True)
        f.write("\n")
    os.replace(tmp, path)


def reproducer(root, finding, prog, seed):
    """Writes `findings/<name>/`: the program's package and `repro.json`, with the command that
    rebuilds it exactly (its digest is in `repro.json`). Returns the directory."""
    base = os.path.join(root, "findings", finding["name"])
    if os.path.isdir(base):
        shutil.rmtree(base)
    os.makedirs(base)
    pkg = prog.write(os.path.join(base, "program"))
    _write_json(os.path.join(base, "repro.json"), {
        "round_seed": seed, "op": prog.op, "seed": prog.seed, "edition": prog.edition,
        "class": prog.cls, "rule": prog.rule, "variant": prog.variant, "expect": prog.expect,
        "digest": prog.digest(), "driver": finding["driver"], "detail": finding["detail"],
        "refactor": finding.get("refactor"), "package": os.path.relpath(pkg, base),
        "rebuild": f"python3 -B -m hunt repro --op {prog.op} --seed {prog.seed} "
                   f"--edition {prog.edition} --out DIR"
                   + (" --twin" if prog.op in VERIFIED_OPERATORS and prog.cls == MUST_REJECT
                      else ""),
        "private": PRIVATE, "minimized": False,
        "minimize": "the generators write one construct per program; triage reduces it further",
    })
    return base


def findings_md(day, seed, findings):
    lines = [f"# Exploratory hunt {day}: findings to triage", "",
             f"**{PRIVATE}**", "",
             f"Round seed {seed}. Each line is a candidate, not a confirmed finding: triage "
             "confirms it and gives it a severity (`hunt saturation triage`).", ""]
    if not findings:
        lines.append("No finding.")
    for f in findings:
        lines.append(f"- [ ] `{f['name']}` ({f['family']}, edition {f['edition']}, "
                     f"{f['driver']}): {f['detail']}. Reproducer: `{f['reproducer']}`.")
    return "\n".join(lines) + "\n"


def sub_runs(una, serve_una, seed, count, z3, workers):
    """The sub-runs, by family: (directory, a function that runs it into the path it is given)."""
    return {
        "W": ("timing", lambda path: costclock.run(una, path, seed,
                                                   max(count, costclock.COUNT), z3)),
        "N": ("servers", lambda path: serving.run(serve_una or una, path, seed,
                                                  server_count(count), z3)),
        "L": ("loops", lambda path: longrun.run(una, path, seed, count, z3)),
        "M": ("numerics", lambda path: numerics.run(una, path, z3, workers, seed)),
        "V": ("verified", lambda path: verified.run(una, path, seed, None, z3, workers)),
    }


def _sub_run(name, fn, out):
    """Runs a sub-run into `out/<name>` and returns its summary, or an error summary when it stops
    before writing one."""
    path = os.path.join(out, name)
    try:
        fn(path)
    except (SystemExit, Exception) as e:  # a sub-run that stops is an error, never a pass
        return {"verdict": "FAIL", "errors": [f"stopped: {e}"], "findings": []}
    try:
        with open(os.path.join(path, "summary.json"), encoding="utf-8") as f:
            return json.load(f)
    except (OSError, ValueError) as e:
        return {"verdict": "FAIL", "errors": [f"{name}: no summary: {e}"], "findings": []}


def known_gap(row):
    """Whether a row of family V is rejected as its known, open completeness gap says
    (`verified.KNOWN_REJECTED`): `verified.verdicts` lists it, and calls it no error."""
    codes = sorted({c[0] for c in (row.get("full") or {}).get("codes", [])})
    return (row["op"] in VERIFIED_OPERATORS and verified.known_rejected_card(row) is not None
            and codes == verified.KNOWN_REJECTED_CODES)


def _sub_live(path):
    """The sub-run's programs judged in their edition, by (family, edition), from its rows."""
    live = Counter()
    for rows_name in ("reject.jsonl", "serve.jsonl", "verified.jsonl"):
        p = os.path.join(path, rows_name)
        if not os.path.exists(p):
            continue
        with open(p, encoding="utf-8") as f:
            for line in f:
                r = json.loads(line)
                if rows_name == "reject.jsonl":
                    ran = (r.get("verdict") in ("accepted", "rejected")
                           and not outside_edition(r.get("codes") or [], r.get("expect")))
                else:
                    # A proven program that a known gap makes rejected is judged, not an error.
                    ran = not r.get("error") and (r.get("check") != "error" or known_gap(r))
                if ran:
                    live[(family_of(r["op"]), r.get("edition", SERVER_EDITIONS[0]))] += 1
    return live


def run(una, out_dir, seed, count, day, tip="", core_check=None, z3=None, serve_una=None,
        dry_run=False, no_native=False, workers=WORKERS):
    """Runs one round. Writes OUT/manifest.jsonl, the drivers' rows, findings/, findings.md and
    summary.json, and returns 0 when the run completed with no finding and no error,
    `EXIT_ENVIRONMENT` (4) on an environment error (the preflight's, or a native leg's), else 1. A
    dry run builds and writes the manifest and the plan, and runs no compiler. `no_native` turns
    the oracle's native sample off (a development build has no runtime beside it); the summary
    says so."""
    outside_repository(out_dir)
    if os.path.exists(out_dir) and os.listdir(out_dir):
        raise SystemExit(f"hunt explore: {out_dir} is not empty; a round writes a fresh directory")
    started = time.monotonic()
    root = drivers.campaign_root(out_dir)
    os.chmod(root, 0o700)  # a finding may be a security matter (`PRIVATE`)
    progs = programs(seed, count)
    if len({p.name for p in progs}) != len(progs):
        raise SystemExit("two programs of the round share a name")
    sub = _sub_programs(seed, count)
    write_manifest(os.path.join(root, "manifest.jsonl"), progs)
    sizes = plan_sizes(progs, sub)
    base = {
        "kind": KIND, "date": day.isoformat(), "seed": seed, "count": count,
        "editions": list(EDITIONS), "families": families(), "tip": tip,
        "native_sample": not no_native, "workers": workers,
        "min_programs": MIN_PROGRAMS, "min_per_edition": MIN_PER_EDITION, "plan": sizes,
    }
    if dry_run:
        summary = dict(base, verdict="DRY-RUN", una=None, round=False,
                       round_problems=["a dry run runs no compiler"], findings=[], errors=[])
        _write_json(os.path.join(root, "summary.json"), summary)
        print(f"hunt explore (dry run): seed {seed}, {sizes['programs']} programs planned")
        for fam, n in sizes["by_family"].items():
            print(f"  {fam}\t{n}")
        print(f"  by edition: {sizes['by_edition']}")
        return 0

    una = os.path.realpath(una)
    version = gate._version(una)
    runtime = None
    if not no_native:
        # The preflight: a native leg without its runtime fails on every sampled program, so no
        # program runs until the runtime is there (or the legs are off).
        runtime, problem = native_runtime(una, version)
        if problem:
            summary = dict(base, verdict="ENVIRONMENT", una=version, round=False,
                           round_problems=[f"environment: {problem}"], findings=[],
                           errors=[f"environment: {problem}"],
                           environment_errors=[problem], native_runtime=None)
            _write_json(os.path.join(root, "summary.json"), summary)
            print(f"hunt explore: environment error before any program ran: {problem}")
            return EXIT_ENVIRONMENT
    core_check = os.path.realpath(core_check) if core_check else None
    z3 = os.path.realpath(z3) if z3 else None
    sandbox.require()
    sandbox.READABLE[:] = [os.path.dirname(p) for p in (una, core_check, z3) if p]
    sandbox.OUT_ROOT[:] = [root]
    key_home = sandbox.make_proof_key()
    atexit.register(sandbox.drop_proof_key, key_home)
    problem = sandbox.own_dir_problem(root, tuple(p for p in (una, core_check, z3) if p))
    if problem:
        raise sandbox.SandboxUnavailable(problem)
    native.RUN_ENV.clear()
    if z3:
        native.RUN_ENV.update(drivers.solver_env(z3))
    if runtime and runtime != "embedded":
        # The sandbox's environment is clean and it reads only named directories: the runtime the
        # preflight found is what each native build links, by name.
        native.RUN_ENV["UNA_RT_LIB"] = runtime
        sandbox.READABLE.append(os.path.dirname(runtime))
    rows = drivers.read_manifest(os.path.join(root, "manifest.jsonl"))
    work = os.path.join(root, "work")
    os.makedirs(work, exist_ok=True)

    def shard(k):
        path = os.path.join(work, f"part{k}")
        os.makedirs(path, exist_ok=True)
        return path

    errors, notes, findings = [], [], []
    environment_errors = []
    # These sub-runs read their module's own worker count (M and V take it as an argument): the
    # cap holds for them too.
    costclock.WORKERS = serving.WORKERS = longrun.WORKERS = workers
    if no_native:
        # The oracle's native sample is by the hash of a program's name (`native.sampled`): below 0,
        # no program is in it.
        native.SAMPLE_BELOW = 0
        notes.append("native: the oracle's native sample is off (--no-native)")
    generator_errors = []
    live = Counter()
    outside = Counter()
    by_name = {p.name: p for p in progs}

    def add_finding(name, driver, detail, refactor=None):
        p = by_name[name]
        findings.append({"name": "-".join([name, driver] + ([refactor] if refactor else [])),
                         "program": name,
                         "op": p.op, "family": family_of(p.op), "edition": p.edition,
                         "seed": p.seed, "driver": driver, "detail": detail,
                         "refactor": refactor})

    # Must-reject: every judged class.
    judged = [r for r in rows if r["class"] in (MUST_REJECT, MUST_ACCEPT, OPEN, RESIDUAL)]
    _, reject_rows = gate._sharded(
        lambda part, buf, k: drivers.must_reject(part, una, shard(k), CHECK_TIMEOUT, buf),
        judged, workers)
    verdict_codes = {}
    for r in reject_rows:
        verdict_codes[r["name"]] = r.get("codes") or []
        if r["verdict"] == "ice":
            add_finding(r["name"], "reject", "the checker stops with an internal error: "
                        + str(r.get("detail", ""))[:200])
        elif r["verdict"] not in ("accepted", "rejected"):
            errors.append(f"reject {r['name']}: {r['verdict']} {str(r.get('detail', ''))[:200]}")
        if r.get("finding"):
            add_finding(r["name"], "reject", "a must-reject program is accepted"
                        if r["class"] == MUST_REJECT else
                        "a closed call, which a correct checker rejects, is accepted")
    out_names = {n for n, c in verdict_codes.items() if outside_edition(c, by_name[n].expect)}
    for line in gate.generator_errors([r for r in reject_rows if r["name"] not in out_names]):
        generator_errors.append(line)

    # Must-keep, on the programs not already known to be outside their edition.
    keep_input = [r for r in rows if r["name"] not in out_names]
    _, keep_rows = gate._sharded(
        lambda part, buf, k: drivers.must_keep(part, una, shard(k), CHECK_TIMEOUT, buf,
                                                  REFACTOR_IDS),
        keep_input, workers)
    generator_errors += gate.keep_generator_errors(keep_rows)
    for r in keep_rows:
        verdict_codes.setdefault(r["name"], r["base"].get("codes") or [])
        if outside_edition(r["base"].get("codes") or [], by_name[r["name"]].expect):
            out_names.add(r["name"])
        for side in ("base", "twin"):
            if r[side]["verdict"] == "ice":
                add_finding(r["name"], "keep", f"the checker stops with an internal error on the "
                            f"{side}", r["refactor"])
            elif r[side]["verdict"] not in ("accepted", "rejected"):
                errors.append(f"keep {r['name']} {r['refactor']} {side}: {r[side]['verdict']}")
        if r.get("direction") == "rejected-to-accepted":
            add_finding(r["name"], "keep", "a refactor that keeps every label turns a rejected "
                        "program into an accepted one", r["refactor"])
        elif r.get("direction") == "accepted-to-rejected":
            notes.append(f"keep {r['name']} {r['refactor']}: accepted to rejected")

    # The oracle, on the programs with a varied literal in their edition.
    varied = [r for r in rows if r.get("vary") and r["name"] not in out_names]
    _, oracle_rows = gate._sharded(
        lambda part, buf, k: oracle.oracle(part, una, shard(k), RUN_TIMEOUT, buf,
                                           drivers.rebuild),
        varied, workers)
    for r in oracle_rows:
        if r.get("error"):
            errors.append(f"oracle {r['name']}: {str(r['error'])[:300]}")
            if environment_error(r["error"]):
                environment_errors.append(f"oracle {r['name']}: {str(r['error'])[:300]}")
        if r.get("finding"):
            seen = sorted({o for v in r.get("variants", []) for o in v.get("observers", [])})
            detail = (f"an observer at {', '.join(seen)} sees the varied literal" if seen else
                      "; ".join(map(str, r.get("violations", []))) or "the oracle reports a leak")
            add_finding(r["name"], "oracle", detail)

    # The re-check comparison, when its tools are given.
    differ_rows = []
    if core_check and z3:
        accepted = [r for r in rows if r["name"] not in out_names]
        _, differ_rows = gate._sharded(
            lambda part, buf, k: drivers.differ(part, una, core_check, shard(k), CHECK_TIMEOUT,
                                                buf, z3=z3),
            accepted, workers)
        for r in differ_rows:
            if r.get("finding"):
                add_finding(r["name"], "differ", r.get("differ_detail") or "the re-check rejects")
            if r.get("differ") == "unknown":
                notes.append(f"differ {r['name']}: unknown: {r.get('differ_detail') or ''}")
    else:
        notes.append("differ: not run (no --core-check and --z3)")

    for name in by_name:
        p = by_name[name]
        key = (family_of(p.op), p.edition)
        if name in out_names:
            outside[key] += 1
        elif name in verdict_codes:
            live[key] += 1
    gen_names = {line.split()[1].rstrip(":") for line in generator_errors}
    for name in gen_names & set(by_name):
        if name not in out_names:
            p = by_name[name]
            live[(family_of(p.op), p.edition)] -= 1

    for name, lines in (("reject", reject_rows), ("keep", keep_rows), ("oracle", oracle_rows),
                        ("differ", differ_rows)):
        with open(os.path.join(root, f"{name}.jsonl"), "w", encoding="utf-8") as f:
            for line in lines:
                f.write(json.dumps(line, sort_keys=True) + "\n")
    sandbox.drop_proof_key(key_home)

    # The other families, each in its own run on the round's seed.
    subs = {}
    sub_names = {p.name: p for ps in sub.values() for p in ps}
    serve = os.path.realpath(serve_una) if serve_una else None
    for fam, (name, fn) in sub_runs(una, serve, seed, count, z3, workers).items():
        s = _sub_run(name, fn, root)
        subs[fam] = {"dir": name, "verdict": s.get("verdict"), "programs": s.get("programs"),
                     "errors": s.get("errors", []), "findings": s.get("findings", [])}
        errors += [f"{name}: {e}" for e in s.get("errors", [])]
        for text in s.get("findings", []):
            # A sub-run's finding names its program, `<op>-<edition>-<seed>-<form>`.
            named = [w.rstrip(":") for w in text.split() if w.rstrip(":") in sub_names]
            if named:
                by_name[named[0]] = sub_names[named[0]]
                add_finding(named[0], name, text)
            else:
                findings.append({"name": f"{name}-{len(findings)}", "program": None, "op": fam,
                                 "family": fam, "edition": SUB_EDITION[fam], "seed": seed,
                                 "driver": name, "detail": text, "refactor": None})
        live.update(_sub_live(os.path.join(root, name)))

    for f in findings:
        if f["program"]:
            f["reproducer"] = os.path.relpath(
                reproducer(root, f, by_name[f["program"]], seed), root)
        else:
            f["reproducer"] = f"{subs[f['family']]['dir']}/ (the sub-run's rows name the program)"

    live = Counter({k: n for k, n in live.items() if n > 0})
    total_live = sum(live.values())
    problems = round_problems(live, total_live, errors, families(), native=not no_native,
                              recheck=bool(core_check and z3))
    if environment_errors:
        problems.insert(0, f"{len(environment_errors)} environment errors in a native leg")
    verdict = ("ENVIRONMENT" if environment_errors else "FINDINGS" if findings else
               "ERRORS" if errors else "CLEAN")
    summary = dict(
        base, verdict=verdict, una=version, round=not problems,
        environment_errors=environment_errors, native_runtime=runtime,
        round_problems=problems,
        judged={"in_edition": total_live,
                "by_family_edition": {f"{f} {e}": n for (f, e), n in sorted(live.items())},
                "outside_edition": {f"{f} {e}": n for (f, e), n in sorted(outside.items())},
                "generator_errors": len(generator_errors)},
        drivers={"reject": len(reject_rows), "keep": len(keep_rows), "oracle": len(oracle_rows),
                 "differ": len(differ_rows)},
        sub_runs=subs, findings=findings, errors=errors, generator_errors=generator_errors,
        notes=notes, seconds=round(time.monotonic() - started, 1))
    _write_json(os.path.join(root, "summary.json"), summary)
    with open(os.path.join(root, "findings.md"), "w", encoding="utf-8") as f:
        f.write(findings_md(day.isoformat(), seed, findings))
    print(f"hunt explore {day.isoformat()}: seed {seed}, {sizes['programs']} programs, "
          f"{total_live} judged in their edition, {sum(outside.values())} outside it")
    print(f"  verdict: {verdict}; findings {len(findings)}, errors {len(errors)}, generator "
          f"errors {len(generator_errors)}; {summary['seconds']} seconds")
    if findings:
        print(f"  {PRIVATE}")
        print(f"  The findings are in {os.path.join(root, 'findings.md')}")
    print("  a round of the saturation rule" if not problems else
          "  not a round: " + "; ".join(problems))
    return 0 if verdict == "CLEAN" else EXIT_ENVIRONMENT if verdict == "ENVIRONMENT" else 1


def parse_day(text):
    return datetime.date.fromisoformat(text) if text else datetime.date.today()


def add_parser(sub):
    ex = sub.add_parser("explore", help="the exploratory run: every family on a fresh seed")
    ex.add_argument("--una", help="the una to judge (not needed with --dry-run)")
    ex.add_argument("--out", required=True)
    g = ex.add_mutually_exclusive_group(required=True)
    g.add_argument("--seed-from-date", action="store_true",
                   help="the seed of --date (today by default), `seed_from_date`")
    g.add_argument("--seed", type=int)
    ex.add_argument("--date", help="the round's date, YYYY-MM-DD (default: today)")
    ex.add_argument("--count", type=int, default=None,
                    help=f"programs per operator and edition (default {default_count()}, "
                         f"for {MIN_PER_EDITION} in each edition), and never fewer than the "
                         "gate's")
    ex.add_argument("--tip", default="", help="the commit of the una judged")
    ex.add_argument("--core-check", help="una-core-check, for the re-check comparison")
    ex.add_argument("--z3", help="the pinned solver")
    ex.add_argument("--serve-una", help="a test build of una for family N (default --una)")
    ex.add_argument("--workers", type=int, default=WORKERS,
                    help=f"parallel compiler jobs, sub-runs included (default {WORKERS}); a "
                         "shared or loaded machine uses fewer")
    ex.add_argument("--no-native", action="store_true",
                    help="turn the oracle's native sample off (a build with no runtime beside it)")
    ex.add_argument("--dry-run", action="store_true",
                    help="build the programs and the plan, run no compiler")
    return ex


def main(a):
    day = parse_day(a.date)
    seed = seed_from_date(day) if a.seed_from_date else a.seed
    count = a.count if a.count is not None else default_count()
    if count < 1:
        raise SystemExit("hunt explore: --count must be at least 1")
    if a.workers < 1:
        raise SystemExit("hunt explore: --workers must be at least 1")
    if not a.dry_run and not a.una:
        raise SystemExit("hunt explore: --una is required unless --dry-run")
    return run(a.una, a.out, seed, count, day, a.tip, a.core_check, a.z3, a.serve_una,
               a.dry_run, a.no_native, a.workers)
