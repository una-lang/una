#!/usr/bin/env python3
"""The self-test of scripts/validate-summary.py (#3015): each fixture in
scripts/validate-summary-fixtures describes the evidence that a run of
.github/workflows/validate.yml uploaded and the conclusions and annotations of its jobs; the test
writes that evidence (two partitions per platform, each artifact with its SHA256SUMS), runs
`validate-summary.py check` on it as the Summary job does, and holds the result, the lines of
summary.md, the exit code and the re-queue decision to the fixture's expectations.

A fixture's `evidence` maps a platform to its artifacts; a platform it leaves out uploaded none.
For a platform, `build` is the build's result (PASS by default) and `shards` maps a shard to
`pass` (two passed tests), `fail` (one passed, one failed), or `cancelled` (a FAIL manifest and no
junit.xml); a shard it leaves out uploaded nothing, and without `shards` every shard passed.
`tamper` names a shard whose junit.xml changes after its SHA256SUMS was written. `jobs` overrides
the jobs of the run by name (every job succeeded otherwise; null removes a job, and a name that
is not a job's adds one, as GitHub lists a matrix job skipped before its matrix expanded), or is
null when the run's jobs were not read. Prints `validate-summary-test: PASS`.
"""

import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPT = os.path.join(HERE, "validate-summary.py")
FIXTURES = os.path.join(HERE, "validate-summary-fixtures")
sys.dont_write_bytecode = True
sys.path.insert(0, HERE)
summary = __import__("validate-summary")

SHA = "6098ae6e7baabf78ca8997c3c57cb508ae72b343"
PARTITIONS = 2
SHARDS = [str(i) for i in range(1, PARTITIONS + 1)] + ["q"]
FAILURES = []


def check(cond, what):
    if not cond:
        FAILURES.append(what)
        print(f"FAIL: {what}")


def sums(d):
    with open(os.path.join(d, "SHA256SUMS"), "w", encoding="utf-8") as f:
        for name in sorted(os.listdir(d)):
            if name != "SHA256SUMS":
                with open(os.path.join(d, name), "rb") as g:
                    f.write(f"{hashlib.sha256(g.read()).hexdigest()}  {name}\n")


def write(path, text):
    with open(path, "w", encoding="utf-8") as f:
        f.write(text)


def junit(cases):
    body = "".join(
        f'<testcase classname="una-cli::cli" name="{name}">{"<failure/>" if failed else ""}</testcase>'
        for name, failed in cases)
    return f'<testsuites><testsuite name="t"><testcase classname="@setup-script:una-rt" name="build"/>{body}</testsuite></testsuites>\n'


def evidence(root, spec):
    for p, art in spec.items():
        d = os.path.join(root, f"validate-build-{p}-{SHA}")
        os.makedirs(d)
        write(os.path.join(d, "build.manifest"),
              f"kind=build\nplatform={p}\ncommit={SHA}\nresult={art.get('build', 'PASS')}\njob_seconds=60\n")
        sums(d)
        shards = art.get("shards", {s: "pass" for s in SHARDS})
        for shard, state in shards.items():
            d = os.path.join(root, f"validate-test-{p}-{shard}-{SHA}")
            os.makedirs(d)
            result = "PASS" if state == "pass" else "FAIL"
            write(os.path.join(d, "partition.manifest"),
                  f"kind=partition\nplatform={p}\nshard={shard}\ncommit={SHA}\nresult={result}\n")
            if state != "cancelled":
                write(os.path.join(d, "junit.xml"),
                      junit([("a_passing_test", False), ("a_failing_test" if state == "fail" else "another_passing_test", state == "fail")]))
            sums(d)
            if art.get("tamper") == shard:
                write(os.path.join(d, "junit.xml"), junit([("a_passing_test", False)]))


def jobs(overrides):
    if overrides is None:
        return None
    names = ["Commit under test"]
    for p in summary.PLATFORMS:
        names.append(f"Build {p}")
        names.extend(f"Test {p} {s}" for s in SHARDS)
    names += [n for n in overrides if n not in names]
    out = []
    for name in names:
        if name in overrides and overrides[name] is None:
            continue
        job = {"name": name, "conclusion": "success", "runner_id": 1, "steps": 10, "annotations": []}
        job.update(overrides.get(name, {}))
        job.setdefault("annotations", [])
        out.append(job)
    out.append({"name": "Summary", "conclusion": None, "runner_id": 2, "steps": 3, "annotations": []})
    return out


def run_fixture(name, fx):
    tmp = tempfile.mkdtemp(prefix="validate-summary-test.")
    try:
        src, out = os.path.join(tmp, "in"), os.path.join(tmp, "out")
        os.makedirs(src)
        evidence(src, fx["evidence"])
        args = [sys.executable, "-I", SCRIPT, "check", src, out]
        js = jobs(fx["jobs"])
        if js is not None:
            path = os.path.join(tmp, "jobs.json")
            with open(path, "w", encoding="utf-8") as f:
                json.dump(js, f)
            args += ["--jobs", path]
        p = subprocess.run(args, capture_output=True, text=True,
                           env={**os.environ, "SHA": SHA, "PARTITIONS": str(PARTITIONS)})
        want = fx["expect"]
        with open(os.path.join(out, "result"), encoding="utf-8") as f:
            result = f.read().strip()
        with open(os.path.join(out, "summary.md"), encoding="utf-8") as f:
            text = f.read()
        check(result == want["result"], f"{name}: result {result}, expected {want['result']}\n{text}")
        check(p.returncode == (0 if want["result"] == "PASS" else 1),
              f"{name}: exit code {p.returncode}\n{p.stdout}{p.stderr}")
        check(f"validate-summary: {result}" in p.stdout, f"{name}: no result line\n{p.stdout}")
        for line in want["contains"]:
            check(line in text, f"{name}: summary.md lacks {line!r}\n{text}")
        for line in want["lacks"]:
            check(line not in text, f"{name}: summary.md has {line!r}\n{text}")
        for kind in ("ENV", "CODE"):
            if f"- {kind}: " in text:
                check(f"::error title={kind}::{kind}: " in p.stdout, f"{name}: no {kind} annotation\n{p.stdout}")
        # The Summary job as the API then reports it: its conclusion and its error annotations.
        if js is not None:
            js[-1]["conclusion"] = "success" if p.returncode == 0 else "failure"
            js[-1]["annotations"] = [l.split("::", 2)[2] for l in p.stdout.splitlines() if l.startswith("::error ")]
        go, why = summary.requeue_decision(js or [], 1, False)
        check(go == want["requeue"], f"{name}: requeue {go} ({why}), expected {want['requeue']}")
        if go:
            # Once only, and never over a newer run that the re-run's concurrency would cancel.
            check(not summary.requeue_decision(js, 2, False)[0], f"{name}: re-queued on attempt 2")
            check(not summary.requeue_decision(js, 1, True)[0], f"{name}: re-queued over a newer run")
    finally:
        shutil.rmtree(tmp)


def main():
    names = sorted(n for n in os.listdir(FIXTURES) if n.endswith(".json"))
    check(len(names) >= 3, "fewer than three fixtures")
    for n in names:
        with open(os.path.join(FIXTURES, n), encoding="utf-8") as f:
            run_fixture(n[:-5], json.load(f))
    print(f"validate-summary-test: {'FAIL' if FAILURES else 'PASS'} ({len(names)} fixtures)")
    return 1 if FAILURES else 0


if __name__ == "__main__":
    sys.exit(main())
