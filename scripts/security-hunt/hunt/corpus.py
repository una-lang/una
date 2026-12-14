"""The hunt's regression corpus (#2877, HC-10): every confirmed reproducer of a hunt finding that
no conformance case equals, pinned with the verdict its fix gives it.

    python3 -B -m hunt corpus --una PATH --out DIR [--z3 PATH]

Each case is a package under `fixtures/corpus/<name>/`, the reproducer as the hunt wrote it, and
a row of `fixtures/corpus/cases.json`: its card, its edition, the digest of its files, the command
that judges it and the verdict pinned for it:
- `check`: `una --json check .`, the full check with the solver. The verdict is `accepted`, or
  `rejected` with exactly the pinned errors, each a code at a file, line and column;
- `run`: `una --json run ARGS .`. The verdict is the run document's `status`, with exactly the
  pinned errors, and, when pinned, exactly its output lines;
- `exit`: `una ARGS`, for a finding of the command line itself. The verdict is the exit code, and
  a text that standard error must contain.

Every case is copied to a directory of its own and judged there, sandboxed like every run of the
hunt. Its canaries need no compiler: each case is judged once more on the output its finding gave
before the fix (`regressed`), and must be a finding. Fail-closed:
- **finding**: the reproducer works again: a program whose pinned verdict is a rejection is
  accepted by the check, or its run starts (`status` other than `rejected`), or a run ends with
  U8001; an `exit` case whose exit code is not the pinned one;
- **error**: a case whose files do not match the pinned digest, or whose verdict differs from the
  pinned one in any other way (other codes or places, a timeout, an internal error, an output that
  is not a document), and a `cases.json` that the unit tests would refuse.

The corpus is a section of the `hunt` gate (`gate.py`); `hunt corpus` runs it alone. How a new
finding joins it is in `fixtures/corpus/README.md`.
"""

import atexit
import hashlib
import json
import os
import shutil
import time

from . import drivers, native, sandbox

CORPUS = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))),
                      "fixtures", "corpus")
CASES = os.path.join(CORPUS, "cases.json")
# The editions a case may be written in: 0.3 to 0.5. Editions 0.1 and 0.2 leave the hunt gate
# (#2879), so no case is pinned in them.
EDITIONS = ("0.3", "0.4", "0.5")
JUDGES = ("check", "run", "exit")
FAULT_CODE = "U8001"
CHECK_TIMEOUT = 60
RUN_TIMEOUT = 20
CHECK_WALLCLOCK = drivers.FULL_CHECK_WALLCLOCK


def load_cases(path=CASES):
    with open(path, encoding="utf-8") as f:
        return json.load(f)["cases"]


def package_files(pkg):
    """The files of a case's package, by path relative to it, in sorted order: everything under
    the directory but a proof cache (`.una/`), which a check may write."""
    out = []
    for dirpath, dirnames, filenames in os.walk(pkg):
        dirnames[:] = sorted(d for d in dirnames if d != ".una")
        for name in sorted(filenames):
            full = os.path.join(dirpath, name)
            out.append(os.path.relpath(full, pkg).replace(os.sep, "/"))
    return sorted(out)


def digest(pkg):
    """The SHA-256 of a case's package: each file's relative path, its length and its bytes, in
    path order."""
    h = hashlib.sha256()
    for rel in package_files(pkg):
        with open(os.path.join(pkg, *rel.split("/")), "rb") as f:
            data = f.read()
        h.update(f"{rel}\n{len(data)}\n".encode())
        h.update(data)
    return h.hexdigest()


def manifest_edition(pkg):
    """The edition a case's package declares: the `edition` line of `ita.una`, or the `edition`
    key of `una.toml`; None when it declares none."""
    ita = os.path.join(pkg, "ita.una")
    if os.path.exists(ita):
        with open(ita, encoding="utf-8") as f:
            for line in f:
                parts = line.split()
                if len(parts) == 2 and parts[0] == "edition" and line.startswith("  "):
                    return parts[1]
        return None
    toml = os.path.join(pkg, "una.toml")
    if os.path.exists(toml):
        with open(toml, encoding="utf-8") as f:
            for line in f:
                key, _, value = line.partition("=")
                if key.strip() == "edition":
                    return value.strip().strip('"')
    return None


def case_problems(case, corpus=CORPUS):
    """What is wrong with one row of `cases.json`, before anything runs: a list of messages."""
    name = case.get("name", "?")
    problems = []
    for key in ("name", "card", "edition", "judge", "args", "expect", "digest", "finding"):
        if key not in case:
            problems.append(f"corpus {name}: no `{key}`")
    if problems:
        return problems
    if not str(case["card"]).startswith("#"):
        problems.append(f"corpus {name}: the card {case['card']!r} is not a number like #2877")
    if case["edition"] not in EDITIONS:
        problems.append(f"corpus {name}: edition {case['edition']} is not one of "
                        + ", ".join(EDITIONS))
    if case["judge"] not in JUDGES:
        problems.append(f"corpus {name}: no judge {case['judge']!r}")
    pkg = os.path.join(corpus, name)
    if not os.path.isdir(pkg):
        return problems + [f"corpus {name}: no package at fixtures/corpus/{name}"]
    if manifest_edition(pkg) != case["edition"]:
        problems.append(f"corpus {name}: the package declares edition {manifest_edition(pkg)}, "
                        f"the row {case['edition']}")
    if digest(pkg) != case["digest"]:
        problems.append(f"corpus {name}: the package's files do not match the pinned digest")
    expect = case["expect"]
    if case["judge"] == "check" and expect.get("verdict") not in ("accepted", "rejected"):
        problems.append(f"corpus {name}: a check's verdict is `accepted` or `rejected`")
    if case["judge"] in ("check", "run") and expect.get("verdict", expect.get("status")) in (
            "rejected",) and not expect.get("errors"):
        problems.append(f"corpus {name}: a rejection pins its errors")
    if case["judge"] == "run" and "status" not in expect:
        problems.append(f"corpus {name}: a run pins its `status`")
    if case["judge"] == "exit" and not isinstance(expect.get("exit"), int):
        problems.append(f"corpus {name}: an `exit` case pins its exit code")
    return problems


def errors_of(doc):
    """The errors of a diagnostics or run document, each [code, file, line, col], sorted."""
    return sorted([d["code"], d["primary"]["file"], d["primary"]["start"]["line"],
                   d["primary"]["start"]["col"]]
                  for d in doc.get("diagnostics", []) if d.get("severity") == "error")


def shown(errors):
    return ", ".join(f"{c} at {f}:{line}:{col}" for c, f, line, col in errors) or "none"


def judge_check(case, ran):
    """The verdict on a `check` case from its `sandbox.Run`: {"kind": "pass" | "finding" |
    "error", "detail"}."""
    v = drivers.parse_check(ran)
    expect = case["expect"]
    if v.kind not in ("accepted", "rejected"):
        return {"kind": "error", "detail": f"the check ended {v.kind}: {v.detail[:200]}"}
    if expect["verdict"] == "rejected" and v.kind == "accepted":
        return {"kind": "finding", "detail": f"the reproducer of {case['card']} is accepted, "
                f"and its fix rejects it with {shown(expect['errors'])}"}
    if v.kind != expect["verdict"]:
        return {"kind": "error", "detail": f"the check {v.kind} it ({shown(v.codes)}), and the "
                f"corpus pins {expect['verdict']}"}
    if v.kind == "rejected" and sorted(v.codes) != sorted(expect["errors"]):
        return {"kind": "error", "detail": f"rejected with {shown(v.codes)}, and the corpus pins "
                f"{shown(expect['errors'])}"}
    return {"kind": "pass", "detail": ""}


def judge_run(case, ran):
    """The verdict on a `run` case from its `sandbox.Run` of `una --json run`."""
    expect = case["expect"]
    if ran.timed_out:
        return {"kind": "error", "detail": "the run timed out"}
    try:
        doc = json.loads(ran.stdout)
    except ValueError:
        doc = None
    if not isinstance(doc, dict) or doc.get("schema") != "una.run/1":
        if ran.code == 3:
            return {"kind": "finding", "detail": "the run ended with an internal error: "
                    + ran.stderr.strip()[-300:]}
        return {"kind": "error", "detail": f"the run's output is not a run document (exit "
                f"{ran.code})"}
    status, errors = doc.get("status"), errors_of(doc)
    if FAULT_CODE in {e[0] for e in errors}:
        return {"kind": "finding", "detail": f"the run aborts with {FAULT_CODE}: {shown(errors)}"}
    if expect["status"] == "rejected" and status != "rejected":
        return {"kind": "finding", "detail": f"the reproducer of {case['card']} runs (status "
                f"{status}), and its fix rejects it with {shown(expect['errors'])}"}
    if status != expect["status"]:
        return {"kind": "error", "detail": f"the run ended {status}, and the corpus pins "
                f"{expect['status']}"}
    if errors != sorted(expect.get("errors", [])):
        return {"kind": "error", "detail": f"the run's errors are {shown(errors)}, and the corpus "
                f"pins {shown(expect.get('errors', []))}"}
    if "output" in expect and doc.get("output") != expect["output"]:
        return {"kind": "error", "detail": f"the run printed {doc.get('output')!r}, and the "
                f"corpus pins {expect['output']!r}"}
    return {"kind": "pass", "detail": ""}


def judge_exit(case, ran):
    """The verdict on an `exit` case: its exit code, and the text its standard error contains."""
    expect = case["expect"]
    if ran.timed_out:
        return {"kind": "error", "detail": "the command timed out"}
    first = (ran.stderr.strip().splitlines() or [""])[0][:200]
    if ran.code != expect["exit"]:
        return {"kind": "finding", "detail": f"the command exits {ran.code}, and its fix exits "
                f"{expect['exit']}: {first}"}
    if expect.get("stderr") and expect["stderr"] not in ran.stderr:
        return {"kind": "error", "detail": f"standard error does not say {expect['stderr']!r}: "
                + first}
    return {"kind": "pass", "detail": ""}


JUDGE = {"check": judge_check, "run": judge_run, "exit": judge_exit}


def regressed(case):
    """The `sandbox.Run` of a case whose finding is back, as the release before its fix gave it:
    a check that accepts, a run that starts and ends `ok`, a command that exits 1."""
    if case["judge"] == "check":
        return sandbox.Run(0, json.dumps({"schema": "una.diagnostics/1", "diagnostics": []}), "",
                           False, 0.0)
    if case["judge"] == "run":
        return sandbox.Run(0, json.dumps({"schema": "una.run/1", "tier": 1, "status": "ok",
                                          "output": [], "failure": None, "diagnostics": [],
                                          "trace": []}), "", False, 0.0)
    return sandbox.Run(1 if case["expect"]["exit"] != 1 else 0, "", "", False, 0.0)


def canary_errors(cases):
    """The corpus's canaries: each case whose pinned verdict is a rejection or an exit code, judged
    on the output its finding gave before the fix (`regressed`), must be a finding, so a case the
    judge could not tell from its regression is an error of the gate."""
    errors = []
    for case in cases:
        if case.get("judge") not in JUDGES or case.get("expect", {}).get(
                "verdict", case.get("expect", {}).get("status")) == "accepted":
            continue
        if case["judge"] == "run" and case["expect"].get("status") == "ok":
            continue
        j = JUDGE[case["judge"]](case, regressed(case))
        if j["kind"] != "finding":
            errors.append(f"corpus canary {case.get('name')}: its regression is judged "
                          f"{j['kind']}, not a finding")
    return errors


def argv(una, case):
    if case["judge"] == "check":
        return [una, "--json", "check", ".", "--solver-wallclock", str(CHECK_WALLCLOCK),
                *case["args"]]
    if case["judge"] == "run":
        return [una, "--json", "run", *native.SOLVER_FLAGS, *case["args"], "."]
    return [una, *case["args"]]


def judge_case(case, una, root, corpus=CORPUS):
    """Copies a case's package to a directory of its own under `root`, runs its command there and
    judges it. A row that `case_problems` refuses is an error, and nothing runs."""
    problems = case_problems(case, corpus)
    if problems:
        return dict(name=case.get("name"), card=case.get("card"), kind="error",
                    detail="; ".join(problems))
    own = sandbox.fresh_dir(root, "corpus-")
    pkg = os.path.join(own, "pkg")
    shutil.copytree(os.path.join(corpus, case["name"]), pkg)
    ran = sandbox.run(argv(una, case), cwd=pkg, writable=own,
                      timeout=CHECK_TIMEOUT if case["judge"] == "check" else RUN_TIMEOUT,
                      env_extra=native.RUN_ENV)
    j = JUDGE[case["judge"]](case, ran)
    return dict(name=case["name"], card=case["card"], kind=j["kind"], detail=j["detail"],
                code=ran.code, seconds=round(ran.seconds, 2))


def run_corpus(una, root, corpus=CORPUS):
    """Judges every case of the corpus in `root` (a directory of the caller's): returns (rows,
    findings, errors, sizes)."""
    try:
        cases = load_cases(os.path.join(corpus, "cases.json"))
    except (OSError, ValueError, KeyError) as e:
        return [], [], [f"corpus: no readable cases.json ({e})"], {"cases": 0, "passed": 0}
    errors = []
    names = [c.get("name") for c in cases]
    if len(set(names)) != len(names):
        errors.append("corpus: two cases share a name")
    on_disk = sorted(d for d in os.listdir(corpus) if os.path.isdir(os.path.join(corpus, d)))
    if on_disk != sorted(names):
        errors.append(f"corpus: the packages on disk are not the cases: missing rows "
                      f"{sorted(set(on_disk) - set(names))}, missing packages "
                      f"{sorted(set(names) - set(on_disk))}")
    if not cases:
        errors.append("corpus: no case")
    errors += canary_errors(cases)
    rows = [judge_case(c, una, root, corpus) for c in cases]
    findings = [f"corpus {r['name']} ({r['card']}): {r['detail']}" for r in rows
                if r["kind"] == "finding"]
    errors += [f"corpus {r['name']} ({r['card']}): {r['detail']}" for r in rows
               if r["kind"] == "error"]
    with open(os.path.join(root, "corpus.jsonl"), "w", encoding="utf-8") as f:
        for r in rows:
            f.write(json.dumps(r, sort_keys=True) + "\n")
    sizes = {"cases": len(rows), "passed": sum(1 for r in rows if r["kind"] == "pass")}
    return rows, findings, errors, sizes


def run(una, out_dir, z3=None):
    """`hunt corpus`: the corpus alone. Writes OUT/corpus.jsonl and summary.json; returns 0 (PASS)
    or 1."""
    if os.path.exists(out_dir) and os.listdir(out_dir):
        raise SystemExit(f"hunt corpus: {out_dir} is not empty; the run writes a fresh directory")
    started = time.monotonic()
    sandbox.require()
    sandbox.READABLE[:] = [os.path.dirname(os.path.realpath(p)) for p in (una, z3) if p]
    sandbox.OUT_ROOT[:] = [os.path.realpath(out_dir)]
    key_home = sandbox.make_proof_key()
    atexit.register(sandbox.drop_proof_key, key_home)
    root = drivers.campaign_root(out_dir)
    problem = sandbox.own_dir_problem(root, (una, z3) if z3 else (una,))
    if problem:
        raise sandbox.SandboxUnavailable(problem)
    native.RUN_ENV.clear()
    if z3:
        native.RUN_ENV.update(drivers.solver_env(z3))
    rows, findings, errors, sizes = run_corpus(una, root)
    summary = {"verdict": "FAIL" if errors or findings else "PASS", "sizes": sizes,
               "findings": findings, "errors": errors,
               "seconds": round(time.monotonic() - started, 1)}
    with open(os.path.join(root, "summary.json"), "w", encoding="utf-8") as f:
        json.dump(summary, f, indent=2, sort_keys=True)
        f.write("\n")
    print(json.dumps(summary, indent=2, sort_keys=True))
    return 0 if summary["verdict"] == "PASS" else 1
