#!/usr/bin/env python3
"""The self-test of scripts/time-policy.py (Owner decision 61, #2827), on fixture repositories
and fake commands: the audit fails closed on an unclassified time-based test file, the noisy
runner's downgrade applies only to tests classed timing-channel and only when the failure is
exactly theirs, and the phase follows the workspace version. Prints `time-policy-test: PASS`.

Usage: scripts/time-policy-test.py
"""

import os
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPT = os.path.join(HERE, "time-policy.py")
FAILURES = []


def check(name, condition, detail=""):
    if not condition:
        FAILURES.append(f"{name}: {detail}")


def run(root, args, env=None, noisy=False):
    environment = {k: v for k, v in os.environ.items() if k != "UNA_TIME_CHANNEL_NOISY"}
    environment["UNA_TIME_POLICY_ROOT"] = root
    if noisy:
        environment["UNA_TIME_CHANNEL_NOISY"] = "1"
    environment.update(env or {})
    return subprocess.run([sys.executable, "-I", "-B", SCRIPT] + args, capture_output=True,
                          text=True, env=environment)


ORACLES = """
#[test]
#[ignore = "security timing oracle"]
fn secret_oracle() { let t = std::time::Instant::now(); let _ = t.elapsed(); }
#[test]
#[ignore = "security timing oracle"]
fn other_oracle() {}
#[test]
#[ignore = "security timing oracle"]
fn guarded_oracle() {}
"""
SCALING = """
mod timing;
#[test]
fn grows() { timing::assert_growth("x", &[1], 0.0, 0.0, 2.0, |_| 1.0); }
"""
PLAIN = "#[test]\nfn nothing_timed() {}\n"
TABLE = ("timing-channel\tcrates/a/tests/oracles.rs\t*\toracles\n"
         + "hard-timeout\tcrates/a/tests/oracles.rs\tguarded_oracle\ta guard\n"
         + "performance\tcrates/a/tests/scaling.rs\t*\tscaling\n")


def fixture(tmp, table=TABLE, files=None, version="0.5.5"):
    root = os.path.join(tmp, "repo")
    os.makedirs(os.path.join(root, "scripts"))
    os.makedirs(os.path.join(root, "crates/a/tests"))
    files = files or {"crates/a/tests/oracles.rs": ORACLES, "crates/a/tests/scaling.rs": SCALING,
                      "crates/a/tests/plain.rs": PLAIN}
    for path, text in files.items():
        with open(os.path.join(root, path), "w", encoding="utf-8") as f:
            f.write(text)
    with open(os.path.join(root, "scripts/time-checks.tsv"), "w", encoding="utf-8") as f:
        f.write("# a comment\n" + table)
    with open(os.path.join(root, "Cargo.toml"), "w", encoding="utf-8") as f:
        f.write(f'[workspace]\nmembers = []\n\n[workspace.package]\nversion = "{version}"\nedition = "2024"\n')
    for args in (["init", "-q"], ["add", "-A"]):
        subprocess.run(["git", "-C", root] + args, check=True, capture_output=True)
    return root


def cargo_output(failed, total_failed=None, extra=""):
    total_failed = len(failed) if total_failed is None else total_failed
    lines = ["running 3 tests"]
    lines += [f"test {name} ... FAILED" for name in failed]
    lines += ["", "failures:", extra,
              f"test result: FAILED. 1 passed; {total_failed} failed; 0 ignored; 0 measured"]
    return "\n".join(lines)


def fake(tmp, output, status):
    path = os.path.join(tmp, "fake-cargo.sh")
    with open(os.path.join(tmp, "out.txt"), "w", encoding="utf-8") as f:
        f.write(output + "\n")
    with open(path, "w", encoding="utf-8") as f:
        f.write(f"#!/bin/sh\ncat '{tmp}/out.txt'\nexit {status}\n")
    os.chmod(path, 0o755)
    return path


def noisy_case(name, failed, want_warn, total_failed=None, extra="", path="crates/a/tests/oracles.rs",
               noisy=True, status=101):
    with tempfile.TemporaryDirectory() as tmp:
        root = fixture(tmp)
        command = fake(tmp, cargo_output(failed, total_failed, extra), status)
        out = run(root, ["noisy-run", "--file", path, "--", command], noisy=noisy)
        if want_warn:
            check(name, out.returncode == 0, f"exit {out.returncode}: {out.stdout}{out.stderr}")
            for test in failed:
                line = (f"time-policy: WARN timing-channel {path}::{test} (noisy runner, needs the "
                        f"quiet-Mac confirmation, #2827)")
                check(name, line in out.stdout.splitlines(), out.stdout)
        else:
            check(name, out.returncode == status, f"exit {out.returncode}: {out.stdout}{out.stderr}")
            check(name, "time-policy: WARN" not in out.stdout, out.stdout)


def main():
    # The audit passes on a classified fixture.
    with tempfile.TemporaryDirectory() as tmp:
        out = run(fixture(tmp), ["audit"])
        check("audit passes", out.returncode == 0 and "audit: PASS" in out.stdout, out.stdout + out.stderr)
    # A time-based test file with no row: unclassified, the audit fails and names it.
    with tempfile.TemporaryDirectory() as tmp:
        files = {"crates/a/tests/oracles.rs": ORACLES, "crates/a/tests/scaling.rs": SCALING,
                 "crates/a/tests/new.rs": "#[test]\nfn t() { let _ = std::time::Instant::now(); }\n"}
        out = run(fixture(tmp, files=files), ["audit"])
        check("unclassified fails", out.returncode == 1 and "crates/a/tests/new.rs: reads a clock" in out.stdout,
              out.stdout)
    # A clock read only in a comment is not a time-based check.
    with tempfile.TemporaryDirectory() as tmp:
        files = {"crates/a/tests/oracles.rs": ORACLES, "crates/a/tests/scaling.rs": SCALING,
                 "crates/a/tests/doc.rs": "// Instant::now() here is prose\n#[test]\nfn t() {}\n"}
        out = run(fixture(tmp, files=files), ["audit"])
        check("comments are prose", out.returncode == 0, out.stdout)
    # A file calling a performance helper, classed otherwise: the audit fails.
    with tempfile.TemporaryDirectory() as tmp:
        table = TABLE.replace("performance\tcrates/a/tests/scaling.rs", "hard-timeout\tcrates/a/tests/scaling.rs")
        out = run(fixture(tmp, table=table), ["audit"])
        check("helper needs performance", out.returncode == 1 and "calls a performance helper" in out.stdout,
              out.stdout)
    # An unknown class, a test the file does not define, a missing file, a malformed row.
    for name, table, words in [
        ("unknown class", TABLE + "speed\tcrates/a/tests/scaling.rs\t*\tx\n", "unknown class speed"),
        ("missing test", TABLE + "hard-timeout\tcrates/a/tests/scaling.rs\tno_such\tx\n", "defines no function no_such"),
        ("missing file", TABLE + "hard-timeout\tcrates/a/tests/gone.rs\t*\tx\n", "is not a tracked file"),
        ("malformed row", TABLE + "hard-timeout\tcrates/a/tests/scaling.rs\n", "not class<TAB>path"),
        ("no clock", TABLE + "hard-timeout\tcrates/a/tests/plain.rs\t*\tx\n", "reads no clock"),
    ]:
        with tempfile.TemporaryDirectory() as tmp:
            out = run(fixture(tmp, table=table), ["audit"])
            check(name, out.returncode == 1 and words in out.stdout, out.stdout + out.stderr)

    # The classes of a file and of a test with its own row.
    with tempfile.TemporaryDirectory() as tmp:
        root = fixture(tmp)
        out = run(root, ["classes", "crates/a/tests/oracles.rs", "guarded_oracle"])
        check("test row", out.stdout.split() == ["hard-timeout"], out.stdout)
        out = run(root, ["classes", "crates/a/tests/oracles.rs", "secret_oracle"])
        check("file row", out.stdout.split() == ["timing-channel"], out.stdout)
        out = run(root, ["classes", "crates/a/tests/plain.rs"])
        check("no class", out.returncode == 1 and out.stdout == "", out.stdout)

    # The noisy runner: the failure of timing-channel tests alone is a warning.
    noisy_case("one oracle warns", ["secret_oracle"], True)
    noisy_case("two oracles warn", ["secret_oracle", "other_oracle"], True)
    # Not noisy: the command's own status, no warning.
    noisy_case("quiet machine blocks", ["secret_oracle"], False, noisy=False)
    # A failing test classed otherwise by its own row: blocking.
    noisy_case("hard timeout blocks", ["guarded_oracle"], False)
    noisy_case("mixed blocks", ["secret_oracle", "guarded_oracle"], False)
    # A name that is no test function of the file, a count that does not match, a signal, or no
    # result line at all (a build error): blocking.
    noisy_case("unknown test blocks", ["not_in_the_file"], False)
    noisy_case("count mismatch blocks", ["secret_oracle"], False, total_failed=2)
    noisy_case("signal blocks", ["secret_oracle"], False,
               extra="error: test failed, process didn't exit successfully: `x` (signal: 11, SIGSEGV)")
    noisy_case("no failed test blocks", [], False)
    # A file that is not timing-channel: blocking, whatever failed.
    noisy_case("performance file blocks", ["grows"], False, path="crates/a/tests/scaling.rs")
    with tempfile.TemporaryDirectory() as tmp:
        root = fixture(tmp)
        command = fake(tmp, "error[E0425]: cannot find value\nerror: could not compile", 101)
        out = run(root, ["noisy-run", "--file", "crates/a/tests/oracles.rs", "--", command], noisy=True)
        check("build error blocks", out.returncode == 101, out.stdout)
        command = fake(tmp, "test result: ok. 3 passed; 0 failed", 0)
        out = run(root, ["noisy-run", "--file", "crates/a/tests/oracles.rs", "--", command], noisy=True)
        check("a pass passes", out.returncode == 0 and "WARN" not in out.stdout, out.stdout)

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
