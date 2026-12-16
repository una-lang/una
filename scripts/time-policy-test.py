#!/usr/bin/env python3
"""The self-test of scripts/time-policy.py (Owner decision 61, #2827), on fixture repositories
and on outputs that libtest printed: the audit fails closed on an unclassified time-based check;
the noisy runner's downgrade applies only on a GitHub-hosted runner, only to tests classed
timing-channel, only when each failure is an oracle's verdict, and only when each such test
passes both of its runs again alone (2 of 3); otherwise, from Owner decision 92, a test of the
allowlist scripts/time-channel-record.tsv whose every failure is its verdict alone is recorded and
the run passes, and anything else (a functional failure, a signal, an `error` line, a test off the
allowlist, a run off a hosted runner) still fails; the quiet Mac's log confirms,
clears or misses a warned test, scoped to its own test binary; and the phase follows the workspace
version. Prints `time-policy-test: PASS`.

The outputs in scripts/time-policy-fixtures are what `cargo test` printed for the fixture test
files oracles.rs and other.rs there (a crate `a`, `--ignored --test-threads=1`, `--nocapture`
unless the name says captured), each test failing when its variable was set:
  hosted-pass                    all of printing, quiet, secret, functional and guarded passed
  hosted-verdict                 secret_oracle failed on its verdict (SECRET_FAILS)
  hosted-two-verdicts            secret_oracle and printing_oracle failed on their verdicts
  hosted-functional              functional_oracle failed on a functional assertion
  hosted-verdict-and-functional  both kinds at once
  hosted-guarded                 guarded_oracle (a hard-timeout row here) failed on a verdict
  hosted-helper                  helper_panic_oracle: a verdict in a helper thread, then a
                                 functional failure of the test itself
  hosted-captured                as hosted-verdict, without --nocapture
  hosted-build-error             oracles.rs did not compile
  rerun-{secret,printing}-{pass,fail}
                                 one test alone (`--exact NAME`), passing or failing: the runs
                                 again alone of Owner decision 67
  mac-*                          `--no-fail-fast --test oracles --test other`: everything passed
                                 (pass), oracles' secret_oracle failed (secret), other's
                                 secret_oracle failed (other), secret_oracle filtered out of both
                                 (not-reached), oracles.rs did not compile (build-error)
The absolute path of the fixture crate is replaced by /work/fixture.

Usage: scripts/time-policy-test.py
"""

import os
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPT = os.path.join(HERE, "time-policy.py")
FIXTURES = os.path.join(HERE, "time-policy-fixtures")
FAILURES = []
HOSTED = {"GITHUB_ACTIONS": "true", "RUNNER_ENVIRONMENT": "github-hosted"}
ORACLES = "crates/a/tests/oracles.rs"
OTHER = "crates/a/tests/other.rs"


def check(name, condition, detail=""):
    if not condition:
        FAILURES.append(f"{name}: {detail}")


def fixture_text(name):
    with open(os.path.join(FIXTURES, name), encoding="utf-8") as f:
        return f.read()


def run(root, args, env=None, noisy=False):
    environment = {k: v for k, v in os.environ.items()
                   if k not in ("UNA_TIME_CHANNEL_NOISY", "GITHUB_ACTIONS", "RUNNER_ENVIRONMENT")}
    environment["UNA_TIME_POLICY_ROOT"] = root
    if noisy:
        environment["UNA_TIME_CHANNEL_NOISY"] = "1"
    environment.update(env or {})
    return subprocess.run([sys.executable, "-I", "-B", SCRIPT] + args, capture_output=True,
                          text=True, env=environment)


SCALING = """
mod timing;
#[test]
fn grows() { timing::assert_growth("x", &[1], 0.0, 0.0, 2.0, |_| 1.0); }
"""
PLAIN = "#[test]\nfn nothing_timed() {}\n"
LIBRARY = """
pub fn product() -> u64 { 1 }
#[cfg(test)]
mod tests {
    #[test]
    fn untimed() { assert_eq!(super::product(), 1); }
}
"""
TABLE = ("timing-channel\tcrates/a/tests/oracles.rs\t*\toracles\n"
         + "hard-timeout\tcrates/a/tests/oracles.rs\tguarded_oracle\ta guard\n"
         + "performance\tcrates/a/tests/scaling.rs\t*\tscaling\n")
# The allowlist of Owner decision 92 of the fixture: secret_oracle, not printing_oracle.
RECORD = "crates/a/tests/oracles.rs\tsecret_oracle\tthe fixture's oracle\n"


def fixture(tmp, table=TABLE, files=None, version="0.5.5", record=RECORD):
    root = os.path.join(tmp, "repo")
    os.makedirs(os.path.join(root, "scripts"))
    for directory in ("crates/a/tests", "crates/a/src"):
        os.makedirs(os.path.join(root, directory))
    base = {ORACLES: fixture_text("oracles.rs"), OTHER: fixture_text("other.rs"),
            "crates/a/tests/scaling.rs": SCALING, "crates/a/tests/plain.rs": PLAIN,
            "crates/a/src/lib.rs": LIBRARY}
    base.update(files or {})
    for path, text in base.items():
        if text is None:
            continue
        os.makedirs(os.path.dirname(os.path.join(root, path)), exist_ok=True)
        with open(os.path.join(root, path), "w", encoding="utf-8") as f:
            f.write(text)
    with open(os.path.join(root, "scripts/time-checks.tsv"), "w", encoding="utf-8") as f:
        f.write("# a comment\n" + table)
    if record is not None:
        with open(os.path.join(root, "scripts/time-channel-record.tsv"), "w", encoding="utf-8") as f:
            f.write("# a comment\n" + record)
    with open(os.path.join(root, "Cargo.toml"), "w", encoding="utf-8") as f:
        f.write(f'[workspace]\nmembers = []\n\n[workspace.package]\nversion = "{version}"\nedition = "2024"\n')
    for args in (["init", "-q"], ["add", "-A"]):
        subprocess.run(["git", "-C", root] + args, check=True, capture_output=True)
    return root


RERUN_FIXTURES = {"secret_oracle": "secret", "printing_oracle": "printing"}


def fake(tmp, output, status, reruns=None):
    """A stand-in cargo that prints `output` and exits with `status`; a run with `--exact NAME`
    (a test run again alone) prints, in turn, the real output of NAME alone passing or failing as
    `reruns[NAME]` lists (`pass` or `fail`, or another test's `printing-pass`; every run passing
    when NAME is not there; or a pair (output, status) of its own)."""
    path = os.path.join(tmp, "fake-cargo.sh")
    with open(os.path.join(tmp, "out.txt"), "w", encoding="utf-8") as f:
        f.write(output)
    for name, short in RERUN_FIXTURES.items():
        for n, outcome in enumerate((reruns or {}).get(name, ["pass", "pass"]), 1):
            if isinstance(outcome, tuple):
                text, code = outcome
            else:
                text = fixture_text(f"rerun-{outcome if '-' in outcome else short + '-' + outcome}.log")
                code = 0 if outcome.endswith("pass") else 101
            with open(os.path.join(tmp, f"rerun.{name}.{n}"), "w", encoding="utf-8") as f:
                f.write(text)
            with open(os.path.join(tmp, f"rerun.{name}.{n}.status"), "w", encoding="utf-8") as f:
                f.write(str(code))
    with open(path, "w", encoding="utf-8") as f:
        f.write(f"""#!/bin/sh
for a; do last=$a; done
case " $* " in
*" --exact "*)
    n=$(cat '{tmp}'/count."$last" 2>/dev/null || echo 0); n=$((n + 1)); echo "$n" > '{tmp}'/count."$last"
    f='{tmp}'/rerun."$last"."$n"
    [ -f "$f" ] || {{ echo "no run $n of $last"; exit 101; }}
    cat "$f"; exit "$(cat "$f.status")" ;;
esac
cat '{tmp}/out.txt'
exit {status}
""")
    os.chmod(path, 0o755)
    return path


def noisy_case(name, output, warned, path=ORACLES, env=HOSTED, noisy=True, status=101, reruns=None,
               runs=None, arguments=("test", "--", "--ignored"), recorded=None, record=RECORD):
    """Runs noisy-run over `output`, the tests that failed run again as `reruns` says; `warned`
    is the tests it must warn of, or None when the failure must stay one; `runs` the `RUNS`
    lines' outcomes it must print, by test; `recorded` the tests it must record (Owner decision
    92), by test, with their outcomes, which also makes it pass."""
    if recorded and warned is None:
        warned = []
    with tempfile.TemporaryDirectory() as tmp:
        root = fixture(tmp, record=record)
        command = fake(tmp, output, status, reruns)
        out = run(root, ["noisy-run", "--file", path, "--", command, *arguments], env=env, noisy=noisy)
        check(name, output in out.stdout, "the command's output is not passed through")
        got = [line for line in out.stdout.splitlines() if line.startswith("time-policy: RUNS")]
        want_runs = [f"time-policy: RUNS timing-channel {path}::{test}={outcomes} (#2827)"
                     for test, outcomes in (runs or {}).items()]
        check(name, got == want_runs, f"{got} != {want_runs}")
        records = [line for line in out.stdout.splitlines() if line.startswith("time-policy: RECORD")]
        want_records = [f"time-policy: RECORD timing-channel {path}::{test}={outcomes} (hosted runner: the quiet Mac "
                        "decides, Owner decision 92)" for test, outcomes in (recorded or {}).items()]
        check(name, records == want_records, f"{records} != {want_records}")
        if warned is not None:
            check(name, out.returncode == 0, f"exit {out.returncode}: {out.stdout[-600:]}{out.stderr}")
            lines = [line for line in out.stdout.splitlines() if line.startswith("time-policy: WARN")]
            want = [f"time-policy: WARN timing-channel {path}::{test} (noisy runner: failed, then passed 2 runs "
                    f"alone, 2 of 3 on x86-64, #2827)" for test in warned]
            check(name, lines == want, f"{lines} != {want}")
        else:
            check(name, out.returncode == status, f"exit {out.returncode}: {out.stdout[-600:]}{out.stderr}")
            check(name, "time-policy: WARN" not in out.stdout, out.stdout[-600:])
        return out


def confirm(root, log, tests):
    out = run(root, ["confirm", "--log", log] + tests)
    return out.returncode, out.stdout.splitlines()


def audit_cases():
    with tempfile.TemporaryDirectory() as tmp:
        out = run(fixture(tmp), ["audit"])
        check("audit passes", out.returncode == 0 and "audit: PASS" in out.stdout, out.stdout + out.stderr)
    cases = [
        # A time-based test file with no row: unclassified, the audit fails and names it.
        ("unclassified fails", {"crates/a/tests/new.rs": "#[test]\nfn t() { let _ = std::time::Instant::now(); }\n"},
         TABLE, "crates/a/tests/new.rs: reads a clock"),
        # The processor clock of common/cpu.rs is a clock.
        ("the processor clock is a clock", {"crates/a/tests/cpu.rs": "#[test]\nfn t() { let _ = cpu::cpu_output(1); }\n"},
         TABLE, "crates/a/tests/cpu.rs: reads a clock"),
        # A unit test of crates/*/src that reads a clock, with no row of its own.
        ("unit test unclassified", {"crates/a/src/lib.rs": LIBRARY.replace(
            "fn untimed() {", "fn untimed() { let _ = std::time::Instant::now();")},
         TABLE, "the unit test untimed reads a clock"),
        # Test code of crates/*/src that reads a clock outside its tests, in a file with no row.
        ("unit test helper unclassified", {"crates/a/src/lib.rs": LIBRARY.replace(
            "    #[test]", "    fn soon() -> bool { std::time::Instant::now().elapsed().as_secs() < 1 }\n    #[test]")},
         TABLE, "outside a #[test] function"),
        # A file of crates/*/src calling a performance helper: refused, whatever its rows.
        ("helper outside tests refused", {"crates/a/src/lib.rs": LIBRARY.replace(
            "assert_eq!(super::product(), 1);", "performance(\"x\", 1.0, 2.0, String::new);")},
         TABLE, "calls a performance helper outside crates/*/tests"),
        # The growth check of decision 67 is a performance helper too (#2993).
        ("growth helper outside tests refused", {"crates/a/src/lib.rs": LIBRARY.replace(
            "assert_eq!(super::product(), 1);", "performance_growth(\"x\", 1.0, 2.0, 3.0, String::new);")},
         TABLE, "calls a performance helper outside crates/*/tests"),
        # A test file whose only clock is the growth check is time-based (#2993).
        ("growth helper is a clock", {"crates/a/tests/growth.rs":
                                      "#[test]\nfn t() { timing::performance_growth(\"x\", 1.0, 2.0, 3.0, String::new); }\n"},
         TABLE, "crates/a/tests/growth.rs: reads a clock"),
        # A file calling a performance helper, classed otherwise.
        ("helper needs performance", {},
         TABLE.replace("performance\tcrates/a/tests/scaling.rs", "hard-timeout\tcrates/a/tests/scaling.rs"),
         "calls a performance helper (it warns"),
        # A row of a file of crates/*/src may not be `*`.
        ("source rows name a test", {"crates/a/src/lib.rs": LIBRARY.replace(
            "fn untimed() {", "fn untimed() { let _ = std::time::Instant::now();")},
         TABLE + "hard-timeout\tcrates/a/src/lib.rs\t*\tx\n", "is library source: name its test"),
        ("unknown class", {}, TABLE + "speed\tcrates/a/tests/scaling.rs\t*\tx\n", "unknown class speed"),
        ("missing test", {}, TABLE + "hard-timeout\tcrates/a/tests/scaling.rs\tno_such\tx\n",
         "defines no function no_such"),
        ("missing file", {}, TABLE + "hard-timeout\tcrates/a/tests/gone.rs\t*\tx\n", "is not a tracked file"),
        ("malformed row", {}, TABLE + "hard-timeout\tcrates/a/tests/scaling.rs\n", "not class<TAB>path"),
        ("no clock", {}, TABLE + "hard-timeout\tcrates/a/tests/plain.rs\t*\tx\n", "reads no clock"),
    ]
    # The allowlist of Owner decision 92: each row a timing-channel test of a test file, by name.
    for name, record, words in [
        ("record of a missing test", RECORD + f"{ORACLES}\tno_such\tx\n", "defines no function no_such"),
        ("record of a hard-timeout test", RECORD + f"{ORACLES}\tguarded_oracle\tx\n",
         "guarded_oracle is not classed timing-channel"),
        ("record of an unclassed file", RECORD + f"{OTHER}\tsecret_oracle\tx\n", "is not classed timing-channel"),
        ("record pattern", RECORD + f"{ORACLES}\t*\tx\n", "not path<TAB>test<TAB>note"),
        ("record of a file outside tests", RECORD + "crates/a/src/lib.rs\tuntimed\tx\n", "not path<TAB>test<TAB>note"),
        ("no record table", None, "cannot read scripts/time-channel-record.tsv"),
    ]:
        with tempfile.TemporaryDirectory() as tmp:
            out = run(fixture(tmp, record=record), ["audit"])
            check(name, out.returncode == 1 and words in out.stdout, out.stdout + out.stderr)
    for name, files, table, words in cases:
        with tempfile.TemporaryDirectory() as tmp:
            out = run(fixture(tmp, table=table, files=files), ["audit"])
            check(name, out.returncode == 1 and words in out.stdout, out.stdout + out.stderr)
    passing = [
        # A clock in a comment or a string is not a clock, and a `//` in a string is no comment.
        ("comments are prose", {"crates/a/tests/doc.rs": "// Instant::now() here is prose\n#[test]\nfn t() {}\n"}, TABLE),
        ("strings are text", {"crates/a/tests/doc.rs": "#[test]\nfn t() { let _ = \"a//b Instant::now()\"; }\n"}, TABLE),
        # A classified unit test of crates/*/src, and its helper.
        ("unit test classified", {"crates/a/src/lib.rs": LIBRARY.replace(
            "    #[test]", "    fn soon() -> bool { std::time::Instant::now().elapsed().as_secs() < 1 }\n    #[test]")
            .replace("fn untimed() {", "fn untimed() { assert!(soon());")},
         TABLE + "hard-timeout\tcrates/a/src/lib.rs\tuntimed\ta guard\n"),
    ]
    for name, files, table in passing:
        with tempfile.TemporaryDirectory() as tmp:
            out = run(fixture(tmp, table=table, files=files), ["audit"])
            check(name, out.returncode == 0, out.stdout + out.stderr)


def classes_cases():
    with tempfile.TemporaryDirectory() as tmp:
        root = fixture(tmp)
        out = run(root, ["classes", ORACLES, "guarded_oracle"])
        check("test row", out.stdout.split() == ["hard-timeout"], out.stdout)
        out = run(root, ["classes", ORACLES, "secret_oracle"])
        check("file row", out.stdout.split() == ["timing-channel"], out.stdout)
        out = run(root, ["classes", "crates/a/tests/plain.rs"])
        check("no class", out.returncode == 1 and out.stdout == "", out.stdout)


def noisy_cases():
    verdict = fixture_text("hosted-verdict.log")
    # An oracle's verdict, under --nocapture and captured: a warning on a hosted runner.
    two = "failed,passed,passed"
    # An oracle's verdict, under --nocapture and captured, that passes both runs alone after it:
    # 2 of 3 on the runner, a warning (Owner decision 67).
    noisy_case("one verdict warns", verdict, ["secret_oracle"], runs={"secret_oracle": two})
    noisy_case("a printing test's verdict warns", fixture_text("hosted-two-verdicts.log"),
               ["printing_oracle", "secret_oracle"], runs={"printing_oracle": two, "secret_oracle": two})
    noisy_case("a captured verdict warns", fixture_text("hosted-captured.log"), ["secret_oracle"],
               runs={"secret_oracle": two})
    # A verdict that fails again in either run alone: 1 of 3 at best, no warning, and the three
    # outcomes are still printed. Off the allowlist of Owner decision 92 it stays a failure.
    noisy_case("a second failure alone off the allowlist blocks", verdict, None,
               reruns={"secret_oracle": ["fail", "pass"]}, runs={"secret_oracle": "failed,failed,passed"}, record="")
    noisy_case("a third failure alone off the allowlist blocks", verdict, None,
               reruns={"secret_oracle": ["pass", "fail"]}, runs={"secret_oracle": "failed,passed,failed"}, record="")
    noisy_case("no allowlist blocks", verdict, None,
               reruns={"secret_oracle": ["fail", "fail"]}, runs={"secret_oracle": "failed,failed,failed"}, record=None)
    noisy_case("a malformed allowlist blocks", verdict, None,
               reruns={"secret_oracle": ["fail", "fail"]}, runs={"secret_oracle": "failed,failed,failed"},
               record=RECORD + "crates/a/tests/oracles.rs\tsecret_*\ta pattern\n")
    # Owner decision 92: on the allowlist, every failure its verdict alone: recorded, and it passes.
    three = "failed,failed,failed"
    out = noisy_case("a verdict failing 3 of 3 is recorded", verdict, None,
                     reruns={"secret_oracle": ["fail", "fail"]}, runs={"secret_oracle": three},
                     recorded={"secret_oracle": three})
    check("the record keeps the verdict lines", "timing-channel verdict: key 0 and key 1 differ" in out.stdout,
          out.stdout[-600:])
    noisy_case("a second failure alone is recorded", verdict, None, reruns={"secret_oracle": ["fail", "pass"]},
               runs={"secret_oracle": "failed,failed,passed"}, recorded={"secret_oracle": "failed,failed,passed"})
    noisy_case("a third failure alone is recorded", verdict, None, reruns={"secret_oracle": ["pass", "fail"]},
               runs={"secret_oracle": "failed,passed,failed"}, recorded={"secret_oracle": "failed,passed,failed"})
    noisy_case("a captured verdict failing 3 of 3 is recorded", fixture_text("hosted-captured.log"), None,
               reruns={"secret_oracle": ["fail", "fail"]}, runs={"secret_oracle": three},
               recorded={"secret_oracle": three})
    # Two tests: the one that passed 2 of 3 warns, the one that did not is recorded.
    noisy_case("a warning beside a record", fixture_text("hosted-two-verdicts.log"), ["printing_oracle"],
               reruns={"secret_oracle": ["fail", "fail"]},
               runs={"printing_oracle": two, "secret_oracle": three}, recorded={"secret_oracle": three})
    # An oracle that is not on the allowlist, beside one that is: a failure.
    out = noisy_case("an oracle off the allowlist blocks", fixture_text("hosted-two-verdicts.log"), None,
                     reruns={"printing_oracle": ["fail", "fail"], "secret_oracle": ["fail", "fail"]},
                     runs={"printing_oracle": three, "secret_oracle": three})
    check("the refusal is named", f"not recorded: {ORACLES}::printing_oracle is not a row of "
          "scripts/time-channel-record.tsv" in out.stdout, out.stdout[-600:])
    # The same verdict with a functional failure beside it: a failure, whatever the allowlist.
    noisy_case("a verdict with a functional failure is not recorded",
               fixture_text("hosted-verdict-and-functional.log"), None,
               reruns={"secret_oracle": ["fail", "fail"]},
               record=RECORD + "crates/a/tests/oracles.rs\tfunctional_oracle\tlisted, still functional\n")
    # A crash (a signal) of the binary, in the first run or in a run alone: a failure.
    noisy_case("a SIGSEGV is not recorded", verdict + "error: test failed, process didn't exit successfully: `x` "
               "(signal: 11, SIGSEGV: invalid memory reference)\n", None, reruns={"secret_oracle": ["fail", "fail"]})
    rerun_fail = fixture_text("rerun-secret-fail.log")
    crash = rerun_fail.replace("error: test failed, to rerun pass `--test oracles`",
                               "error: test failed, to rerun pass `--test oracles`\n\nCaused by:\n  process didn't exit "
                               "successfully: `x --exact secret_oracle` (signal: 11, SIGSEGV: invalid memory reference)")
    noisy_case("a SIGSEGV of a run alone is not recorded", verdict, None,
               reruns={"secret_oracle": ["fail", (crash, 101)]}, runs={"secret_oracle": three})
    # A run alone that fails on something else than its verdict, or prints `error`: a failure.
    functional = rerun_fail.replace("timing-channel verdict: key 0", "assertion failed: the server answered key 0")
    noisy_case("a run alone failing functionally is not recorded", verdict, None,
               reruns={"secret_oracle": [(functional, 101), "fail"]}, runs={"secret_oracle": three})
    erring = rerun_fail.replace("probe 0ns\n", "probe 0ns\nerror: the server closed the connection\n")
    noisy_case("a run alone printing an error is not recorded", verdict, None,
               reruns={"secret_oracle": ["fail", (erring, 101)]}, runs={"secret_oracle": three})
    noisy_case("a first run printing an error is not recorded",
               verdict.replace("probe 0ns\n", "probe 0ns\nError: the server closed the connection\n"), None,
               reruns={"secret_oracle": ["fail", "fail"]}, runs={"secret_oracle": three})
    # A run alone that exits non-zero with no failure in its output: a failure.
    noisy_case("a run alone that exits 1 and passed is not recorded", verdict, None,
               reruns={"secret_oracle": ["fail", (fixture_text("rerun-secret-pass.log"), 1)]},
               runs={"secret_oracle": three})
    # Off a hosted runner, or not marked: the command exactly, its output alone, and its status.
    for label, env, noisy in [("off a hosted runner", {}, True), ("a self-hosted runner",
                              {"GITHUB_ACTIONS": "true", "RUNNER_ENVIRONMENT": "self-hosted"}, True),
                              ("not marked", HOSTED, False)]:
        out = noisy_case(f"{label}: no record", verdict, None, env=env, noisy=noisy,
                         reruns={"secret_oracle": ["fail", "fail"]})
        ignored = [line for line in out.stdout.splitlines() if line.startswith("time-policy:")]
        # Exactly the command's output, after the one line that says the mark is ignored, if marked.
        mark = ignored[0] + "\n" if noisy and ignored else ""
        check(f"{label}: nothing of the policy but the ignored mark",
              len(ignored) == (1 if noisy else 0)
              and (not noisy or "UNA_TIME_CHANNEL_NOISY=1 ignored: not a GitHub-hosted runner" in ignored[0]),
              f"{ignored}")
        check(f"{label}: the output is the command's", out.stdout == mark + verdict, out.stdout[-300:])
    noisy_case("one of two tests failing again blocks", fixture_text("hosted-two-verdicts.log"), None,
               reruns={"printing_oracle": ["pass", "fail"]},
               runs={"printing_oracle": "failed,passed,failed", "secret_oracle": two})
    # A run alone that exits 0 but ran another test is no pass.
    noisy_case("a run alone of another test blocks", verdict, None,
               reruns={"secret_oracle": ["printing-pass", "pass"]}, runs={"secret_oracle": "failed,failed,passed"})
    # A command that takes no test arguments cannot run a test alone: blocking.
    noisy_case("no test arguments blocks", verdict, None, arguments=())
    # A pass passes, with no warning.
    noisy_case("a pass passes", fixture_text("hosted-pass.log"), [], status=0)
    # Not a hosted runner, or not marked: the command's own status, and a line when the mark is ignored.
    out = noisy_case("a mark off a hosted runner is ignored", verdict, None, env={})
    check("the ignored mark is said", "UNA_TIME_CHANNEL_NOISY=1 ignored: not a GitHub-hosted runner" in out.stdout,
          out.stdout[:400])
    noisy_case("a self-hosted runner blocks", verdict, None,
               env={"GITHUB_ACTIONS": "true", "RUNNER_ENVIRONMENT": "self-hosted"})
    noisy_case("not marked blocks", verdict, None, noisy=False)
    # A failure that is not an oracle's verdict, alone or with one: blocking.
    noisy_case("a functional failure blocks", fixture_text("hosted-functional.log"), None)
    noisy_case("a verdict with a functional failure blocks", fixture_text("hosted-verdict-and-functional.log"), None)
    noisy_case("a verdict in a helper thread does not cover the test", fixture_text("hosted-helper.log"), None)
    # A timing-channel test that fails at build time: blocking.
    noisy_case("a build error blocks", fixture_text("hosted-build-error.log"), None)
    # A failing test classed otherwise by its own row: blocking.
    noisy_case("a hard-timeout test blocks", fixture_text("hosted-guarded.log"), None)
    # A signal, a second binary, the binary of another file, a cut log: blocking.
    noisy_case("a signal blocks", verdict + "error: test failed, process didn't exit successfully: `x` "
               "(signal: 11, SIGSEGV)\n", None)
    noisy_case("two binaries block", fixture_text("mac-secret.log"), None)
    noisy_case("another file's binary blocks", verdict, None, path=OTHER)
    cut = verdict[:verdict.index("failures:\n\nfailures:")]
    noisy_case("a cut log blocks", cut, None)
    # The one-line shape that libtest does not print under --nocapture: no binary, blocking.
    noisy_case("a made-up shape blocks", "test secret_oracle ... FAILED\n\nfailures:\n\nfailures:\n    secret_oracle\n\n"
               "test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured\n", None)
    # A file that is not timing-channel: blocking, whatever failed.
    noisy_case("performance file blocks", verdict, None, path="crates/a/tests/scaling.rs")


def confirm_cases():
    with tempfile.TemporaryDirectory() as tmp:
        root = fixture(tmp)
        log = lambda name: os.path.join(FIXTURES, name)  # noqa: E731
        both = [f"{ORACLES}::secret_oracle", f"{OTHER}::secret_oracle"]
        for name, file, want in [
            ("the Mac passed both", "mac-pass.log", ["cleared", "cleared"]),
            ("the Mac failed oracles' test", "mac-secret.log", ["confirmed", "cleared"]),
            # The same name in another binary: each lookup is scoped to its own file's binary.
            ("the Mac failed other's test", "mac-other.log", ["cleared", "confirmed"]),
            ("the Mac did not reach it", "mac-not-reached.log", ["missing", "missing"]),
            ("the Mac could not build it", "mac-build-error.log", ["missing", "missing"]),
            ("no log", "no-such.log", ["missing", "missing"]),
        ]:
            code, lines = confirm(root, log(file), both)
            check(name, code == 0 and lines == [f"{w} {t}" for w, t in zip(want, both)], f"{code} {lines}")
        # A log cut before the binary's `test result:` line: it did not finish, so not cleared.
        text = fixture_text("mac-pass.log")
        cut = os.path.join(tmp, "cut.log")
        with open(cut, "w", encoding="utf-8") as f:
            f.write(text[:text.index("test result: ok. 3 passed")])
        code, lines = confirm(root, cut, [both[0]])
        check("a cut log is missing", lines == [f"missing {both[0]}"], f"{lines}")
        # The binary twice in one log: not cleared.
        twice = os.path.join(tmp, "twice.log")
        with open(twice, "w", encoding="utf-8") as f:
            f.write(text + text)
        code, lines = confirm(root, twice, [both[0]])
        check("a binary twice is missing", lines == [f"missing {both[0]}"], f"{lines}")
        # The one-line shape: no binary, so missing, never cleared.
        made_up = os.path.join(tmp, "made-up.log")
        with open(made_up, "w", encoding="utf-8") as f:
            f.write("test secret_oracle ... ok\n\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured\n")
        code, lines = confirm(root, made_up, [both[0]])
        check("a made-up shape is missing", lines == [f"missing {both[0]}"], f"{lines}")
        # The failed tests of a log, from its `failures:` lists, whatever --nocapture printed.
        out = run(root, ["failed", "--log", log("hosted-two-verdicts.log")])
        check("failed names", out.stdout.split() == ["printing_oracle", "secret_oracle"], out.stdout)
        out = run(root, ["failed", "--log", log("mac-other.log")])
        check("failed names of two binaries", out.stdout.split() == ["secret_oracle"], out.stdout)
        # A name that is not PATH::TEST of a test file: a usage error.
        out = run(root, ["confirm", "--log", log("mac-pass.log"), "secret_oracle"])
        check("a bare name is refused", out.returncode == 2, out.stdout + out.stderr)


def main():
    audit_cases()
    classes_cases()
    noisy_cases()
    confirm_cases()
    # The phase: warn before 1.0.0, block from it.
    for version, want in [("0.5.5", "warn"), ("0.99.0", "warn"), ("1.0.0", "block"), ("2.1.0", "block")]:
        with tempfile.TemporaryDirectory() as tmp:
            out = run(fixture(tmp, version=version), ["phase"])
            check(f"phase {version}", out.stdout.strip() == want, out.stdout + out.stderr)

    if FAILURES:
        for failure in FAILURES:
            print(f"time-policy-test: FAIL {failure}")
        return 1
    print("time-policy-test: PASS")
    return 0


if __name__ == "__main__":
    sys.exit(main())
