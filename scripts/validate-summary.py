#!/usr/bin/env python3
"""The Summary of .github/workflows/validate.yml (#2690, #3015): checks and counts the evidence of
the hosted test jobs, and tells a red that the code caused from a red that GitHub's runner pool
caused.

  check EVIDENCE OUT [--jobs JOBS.json]
      Reads the build and partition evidence of every platform under EVIDENCE (the artifacts
      validate-build-<platform>-<sha> and validate-test-<platform>-<shard>-<sha>), checks each
      artifact against its SHA256SUMS, counts the tests, and writes summary.md, per-binary.tsv,
      failures.tsv and result into OUT. The commit is $SHA and the partition count $PARTITIONS.
      JOBS.json, written by `jobs`, holds the jobs of the run; with it, a missing or incomplete
      piece of evidence whose job was cancelled, or never started because no runner was
      acquired, is an environment failure (`ENV: ...`), and every other problem is a code
      failure (`CODE: ...`). A failed test is always a code failure. Without JOBS.json every
      problem is a code failure, as before #3015.
      result is PASS (no problem), ENV (environment failures only) or FAIL (at least one code
      failure). Exit code 0 on PASS, 1 otherwise: an environment failure is never a PASS.

  jobs REPO RUN_ID OUT.json
      Reads the latest attempt's jobs of the run through the GitHub API ($GH_TOKEN, permissions
      actions: read and checks: read), with the annotations of every job that did not succeed.
      Exit code 0 also when the API cannot be read: `check` then classifies nothing.

  requeue REPO RUN_ID [--dry-run]
      Re-runs the failed and cancelled jobs of a completed first attempt once, only when the
      Summary reported environment failures and no code failure, every class F job that did not
      succeed was lost because no runner was acquired, and no newer
      run of the workflow is queued or running (a re-run joins the workflow's concurrency group
      and would cancel it). Needs actions: write. Exit code 0 whether or not it re-queued.

The self-test is scripts/validate-summary-test.py.
"""

import collections
import hashlib
import json
import os
import sys
import urllib.error
import urllib.request
import xml.etree.ElementTree as ET

# Linux arm64 stops until a Linux arm64 target returns, not before v1.0 is tagged (ADR 0124's
# amendment of 2026-12-17, #3263).
PLATFORMS = ["linux-x86-64", "macos-arm64"]
NOT_ACQUIRED = "was not acquired by Runner"
# The builds that a platform's test jobs need (the `needs` of test-linux and test-macos).
NEEDS = {"linux-x86-64": ["linux-x86-64"],
         "macos-arm64": ["macos-arm64"]}
API = "https://api.github.com"


# ---------------------------------------------------------------------------------------------
# The jobs of the run and their classification.

def job_platform(name):
    """The platform that a job named `Build <p>` or `Test <p> <shard>` runs on, or None."""
    parts = name.split()
    if len(parts) >= 2 and parts[0] in ("Build", "Test") and parts[1] in PLATFORMS:
        return parts[1]
    return None


def lost(job):
    """Why the environment lost a job (no runner acquired, or cancelled), or None."""
    if any(NOT_ACQUIRED in a for a in job.get("annotations", [])):
        return f"{job_platform(job['name']) or job['name']} runner not acquired"
    if job.get("conclusion") == "cancelled":
        if not job.get("runner_id") and not job.get("steps"):
            return f"{job['name']} cancelled before a runner started it"
        return f"{job['name']} cancelled"
    return None


def environment_losses(jobs):
    """Maps the name of every job that the environment lost to the reason."""
    return {j["name"]: why for j in jobs for why in [lost(j)] if why}


def lost_to_environment(job, losses):
    """Why the environment lost the evidence of `job` (`Build <p>` or `Test <p> <shard>`), or
    None: the job itself was lost, or it is a test job and a build that it needs was lost, so it
    could not run. GitHub lists a matrix job that was skipped before its matrix expanded once,
    under its unexpanded name, so a skipped test job is not looked up by name."""
    if job in losses:
        return losses[job]
    p = job_platform(job)
    if job.startswith("Test ") and p:
        for b in NEEDS[p]:
            if f"Build {b}" in losses:
                return losses[f"Build {b}"]
    # Nothing shows that the environment lost it: its missing evidence stays a code failure.
    return None


# ---------------------------------------------------------------------------------------------
# check

def manifest(path):
    with open(path, encoding="utf-8") as f:
        return dict(l.rstrip("\n").split("=", 1) for l in f if "=" in l)


def check(src, out, sha, partitions, jobs=None):
    """Writes the summary into `out` and returns its result: PASS, ENV or FAIL."""
    # Each problem: (the job whose evidence it concerns, whether a failed test shows it, text).
    problems = []
    rows, per_binary = [], collections.Counter()
    totals = collections.defaultdict(collections.Counter)
    failures = []

    def checked(d, job):
        sums = os.path.join(d, "SHA256SUMS")
        if not os.path.exists(sums):
            problems.append((job, False, f"{d}: no SHA256SUMS"))
            return False
        with open(sums, encoding="utf-8") as f:
            for line in f:
                digest, name = line.split(None, 1)
                name = name.strip().lstrip("*")
                path = os.path.join(d, name)
                if not os.path.isfile(path):
                    problems.append((job, False, f"{d}/{name}: missing"))
                    return False
                with open(path, "rb") as g:
                    if hashlib.sha256(g.read()).hexdigest() != digest:
                        problems.append((job, False, f"{d}/{name}: digest differs"))
                        return False
        return True

    for p in PLATFORMS:
        job = f"Build {p}"
        d = os.path.join(src, f"validate-build-{p}-{sha}")
        if not os.path.isdir(d) or not checked(d, job):
            problems.append((job, False, f"{p}: no checked build evidence"))
        else:
            m = manifest(os.path.join(d, "build.manifest"))
            rows.append(("build", p, "", m.get("result"), m.get("job_seconds"),
                         m.get("z3_library_sha256"), m.get("z3_library_is_lock")))
            if m.get("result") != "PASS" or m.get("commit") != sha:
                problems.append((job, False, f"{p}: build {m.get('result')} on {m.get('commit')}"))
        for shard in [str(i) for i in range(1, partitions + 1)] + ["q"]:
            job = f"Test {p} {shard}"
            d = os.path.join(src, f"validate-test-{p}-{shard}-{sha}")
            if not os.path.isdir(d) or not checked(d, job):
                if shard != "q":
                    problems.append((job, False, f"{p} {shard}: no checked evidence"))
                continue
            m = manifest(os.path.join(d, "partition.manifest"))
            rows.append(("test", p, shard, m.get("result"), m.get("job_seconds"),
                         m.get("tests"), m.get("failed")))
            if m.get("commit") != sha:
                problems.append((job, False, f"{p} {shard}: commit {m.get('commit')}"))
            junit = os.path.join(d, "junit.xml")
            if not os.path.exists(junit):
                if shard != "q":
                    problems.append((job, False, f"{p} {shard}: no junit.xml"))
                continue
            group = "class-q" if shard == "q" else "class-f"
            for case in ET.parse(junit).getroot().iter("testcase"):
                binary = case.get("classname", "")
                bad = case.find("failure") is not None or case.find("error") is not None
                if binary.startswith("@setup-script:"):
                    # The setup script of .config/nextest.toml, not a test.
                    if bad:
                        problems.append((job, True, f"{p} shard {shard}: setup script {binary} failed"))
                    continue
                state = "failed" if bad else "skipped" if case.find("skipped") is not None else "passed"
                totals[(p, group)][state] += 1
                per_binary[(p, group, binary, state)] += 1
                if state == "failed":
                    failures.append(f"{p}\t{shard}\t{binary}\t{case.get('name')}")
                    if shard != "q":
                        problems.append((job, True, f"{p} shard {shard}: {binary} {case.get('name')} failed"))
            if m.get("result") != "PASS" and shard != "q":
                problems.append((job, False, f"{p} shard {shard}: {m.get('result')}"))

    # Classification (#3015): a problem is the environment's only when its job was lost (not
    # acquired, or cancelled), or a build it needs was, and no failed test shows it.
    losses = environment_losses(jobs) if jobs is not None else {}
    code, env = [], collections.OrderedDict()
    for job, failed_test, text in problems:
        why = None if failed_test else lost_to_environment(job, losses)
        if why:
            names = env.setdefault(why, [])
            if job not in names:
                names.append(job)
        else:
            code.append(text)

    with open(os.path.join(out, "per-binary.tsv"), "w", encoding="utf-8") as f:
        f.write("platform\tclass\tbinary\tstate\tcount\n")
        for (p, g, b, s), n in sorted(per_binary.items()):
            f.write(f"{p}\t{g}\t{b}\t{s}\t{n}\n")
    with open(os.path.join(out, "failures.tsv"), "w", encoding="utf-8") as f:
        f.write("platform\tshard\tbinary\ttest\n")
        f.writelines(l + "\n" for l in failures)
    result = "FAIL" if code else "ENV" if env else "PASS"
    with open(os.path.join(out, "summary.md"), "w", encoding="utf-8") as f:
        f.write(f"# Hosted validation of {sha}\n\n")
        f.write(f"Result: {result}\n\n")
        f.write("| platform | class | passed | failed | skipped |\n|---|---|---|---|---|\n")
        for (p, g), c in sorted(totals.items()):
            f.write(f"| {p} | {g} | {c['passed']} | {c['failed']} | {c['skipped']} |\n")
        f.write("\n| job | platform | shard | result | seconds | tests or Z3 digest | failed or lock |\n"
                "|---|---|---|---|---|---|---|\n")
        for r in rows:
            f.write("| " + " | ".join(str(x or "") for x in r) + " |\n")
        f.write("\n")
        if code:
            f.write("Code failures:\n" + "".join(f"- CODE: {x}\n" for x in code))
        if env:
            f.write("Environment failures (GitHub's runners, not the code; never a pass):\n")
            for why, names in env.items():
                f.write(f"- ENV: {why} (no complete evidence from {', '.join(names)})\n")
        if jobs is None and problems:
            f.write("The run's jobs were not read: no problem is classified as the environment's.\n")
        if not problems:
            f.write("No problem: every class F partition passed.\n")
    with open(os.path.join(out, "result"), "w", encoding="utf-8") as f:
        f.write(result + "\n")
    return result


# ---------------------------------------------------------------------------------------------
# requeue

def requeue_decision(jobs, attempt, others_active):
    """Whether to re-run the failed jobs of a completed attempt, and why: only when the Summary's
    annotations hold an ENV line and no CODE line, and every failed class F job was lost because
    no runner was acquired."""
    if attempt != 1:
        return False, f"attempt {attempt}: a lost job is re-queued once only"
    if others_active:
        return False, "a newer run of the workflow is queued or running"
    notes = [a for j in jobs if j["name"] == "Summary" for a in j.get("annotations", [])]
    if not any(a.startswith("ENV: ") for a in notes) or any(a.startswith("CODE: ") for a in notes):
        return False, "the Summary did not classify the run as an environment failure only"
    bad = [j for j in jobs
           if j.get("conclusion") not in ("success", "skipped", None)
           and j["name"] != "Summary" and not j["name"].endswith(" q")]
    if not bad:
        return False, "no class F job failed"
    real = [j["name"] for j in bad if not any(NOT_ACQUIRED in a for a in j.get("annotations", []))]
    if real:
        return False, "a job failed for another reason than a lost runner: " + ", ".join(real)
    return True, "re-queued, no runner acquired for: " + ", ".join(j["name"] for j in bad)


# ---------------------------------------------------------------------------------------------
# The GitHub API.

def api(method, path, token):
    req = urllib.request.Request(API + path, method=method, headers={
        "Accept": "application/vnd.github+json",
        "Authorization": f"Bearer {token}",
        "X-GitHub-Api-Version": "2022-11-28",
        "User-Agent": "una-validate-summary",
    })
    with urllib.request.urlopen(req, timeout=30) as r:
        body = r.read()
        return json.loads(body) if body else None


def read_jobs(repo, run_id, token):
    jobs, page = [], 1
    while True:
        data = api("GET", f"/repos/{repo}/actions/runs/{run_id}/jobs?filter=latest&per_page=100&page={page}", token)
        jobs.extend(data["jobs"])
        if len(data["jobs"]) < 100:
            break
        page += 1
    out = []
    for j in jobs:
        notes = []
        if j.get("conclusion") not in ("success", "skipped") and j.get("check_run_url"):
            path = j["check_run_url"].removeprefix(API) + "/annotations"
            notes = [a.get("message", "") for a in api("GET", path, token) or []]
        out.append({"name": j["name"], "conclusion": j.get("conclusion"),
                    "runner_id": j.get("runner_id") or 0, "steps": len(j.get("steps") or []),
                    "annotations": notes})
    return out


def main(argv):
    if len(argv) >= 3 and argv[0] == "check":
        src, out = argv[1], argv[2]
        jobs = None
        if argv[3:5] and argv[3] == "--jobs":
            if os.path.exists(argv[4]):
                with open(argv[4], encoding="utf-8") as f:
                    jobs = json.load(f)
        os.makedirs(out, exist_ok=True)
        result = check(src, out, os.environ["SHA"], int(os.environ["PARTITIONS"]), jobs)
        with open(os.path.join(out, "summary.md"), encoding="utf-8") as f:
            for line in f:
                if line.startswith("- ENV: ") or line.startswith("- CODE: "):
                    kind = line[2:].split(":", 1)[0]
                    print(f"::error title={kind}::{line[2:].strip()}")
        print(f"validate-summary: {result}")
        return 0 if result == "PASS" else 1
    if len(argv) == 4 and argv[0] == "jobs":
        repo, run_id, out = argv[1:]
        try:
            jobs = read_jobs(repo, run_id, os.environ["GH_TOKEN"])
        except (KeyError, OSError, urllib.error.URLError, ValueError) as e:
            print(f"warning: the run's jobs were not read ({e}); no environment classification")
            return 0
        with open(out, "w", encoding="utf-8") as f:
            json.dump(jobs, f, indent=1)
        print(f"{len(jobs)} jobs read")
        return 0
    if len(argv) in (3, 4) and argv[0] == "requeue" and argv[3:] in ([], ["--dry-run"]):
        repo, run_id = argv[1], argv[2]
        token = os.environ["GH_TOKEN"]
        run = api("GET", f"/repos/{repo}/actions/runs/{run_id}", token)
        newer = api("GET", f"/repos/{repo}/actions/workflows/{run['workflow_id']}/runs?per_page=20", token)
        # The runs in the same concurrency group of validate.yml: pushes to one branch, or
        # dispatches of one commit. A newer or still active one supersedes this run.
        def same_group(r):
            if r["event"] != run["event"]:
                return False
            if run["event"] == "push":
                return r["head_branch"] == run["head_branch"]
            return r["display_title"] == run["display_title"] and r["head_sha"] == run["head_sha"]
        others = [r for r in newer["workflow_runs"] if r["id"] != run["id"] and same_group(r) and (
            r["status"] != "completed" or r["created_at"] > run["created_at"])]
        jobs = read_jobs(repo, run_id, token)
        go, why = requeue_decision(jobs, run["run_attempt"], bool(others))
        print(why)
        if go and argv[3:] != ["--dry-run"]:
            api("POST", f"/repos/{repo}/actions/runs/{run_id}/rerun-failed-jobs", token)
            print(f"::notice::run {run_id} re-queued once: {why}")
        return 0
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
