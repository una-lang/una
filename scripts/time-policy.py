#!/usr/bin/env python3
"""The policy of time-based checks (Owner decision 61, #2827; docs/release-gates.md §2
"Time-based checks"). Python 3, standard library only.

Every check whose verdict reads a clock has one class in scripts/time-checks.tsv:

  performance     a duration budget, a scaling bound, a throughput floor: it measures speed.
                  Until the workspace reaches 1.0.0 it warns over its limit and fails only at 3
                  times it (crates/una-cli/tests/common/timing.rs, and the hunt's budget in
                  scripts/security-hunt/hunt/gate.py); from 1.0.0 it fails at its limit.
  timing-channel  a statistical oracle of whether time depends on a secret: security. It always
                  fails on the quiet Mac. On a noisy machine (a GitHub-hosted runner,
                  UNA_TIME_CHANNEL_NOISY=1) a failure of one of its tests is a warning that needs
                  the quiet Mac's confirmation: the `linux` gate of scripts/release-gates.sh
                  passes only when the `timing-channels` gate of the same run passed, fails when
                  it failed (a confirmed failure is a security card), and could not run otherwise.
  hard-timeout    a guard against a hang or a runaway (a watchdog, a deadline that only a hang
                  reaches, a job's time limit): it always fails.

A check with no class stays blocking: nothing here softens it (fail closed). The table's rows are
`class<TAB>path<TAB>scope<TAB>note`: path a file of the repository, scope `*` (every time-based
check of the file) or a test function's name (that test alone, which then takes this class
instead of the file's). A file may have rows of several classes.

  classes PATH [TEST]  Prints the classes of PATH (or of its TEST), one per line; exit 1 when none.
  audit                Fails, naming each, on a test file of crates/*/tests that reads a clock or
                       sets a deadline and has no row; on a row whose file does not exist or does
                       not read one; on a file that calls a performance helper and is not classed
                       performance; on a row of an unknown class; and on a test named in a row
                       that its file does not define.
  noisy-run --file PATH -- COMMAND...
                       Runs COMMAND (a `cargo test` of the test file PATH), its output passed
                       through. Exit 0 when it passes. When it fails and UNA_TIME_CHANNEL_NOISY is
                       1, the failure is only a warning when all of this holds: PATH is classed
                       timing-channel, and each failing test is classed timing-channel (its own
                       row, else the file's); the
                       output has exactly one `test result: FAILED. P passed; F failed` line and
                       exactly F distinct `test NAME ... FAILED` lines, each NAME a test function
                       of PATH; and no line says the test binary was killed by a signal. Then it
                       prints one line `time-policy: WARN timing-channel PATH::NAME (noisy runner,
                       needs the quiet-Mac confirmation, #2827)` a test and exits 0; otherwise it
                       exits with COMMAND's status (at least 1). Without UNA_TIME_CHANNEL_NOISY=1
                       it is COMMAND, exactly.
  phase                Prints `warn` (performance checks warn: the workspace version is below
                       1.0.0) or `block`, from [workspace.package] of Cargo.toml.

Self-test: scripts/time-policy-test.py.
"""

import os
import re
import subprocess
import sys

CLASSES = ("performance", "timing-channel", "hard-timeout")
TABLE = "scripts/time-checks.tsv"

# What makes a test file time-based: it reads a clock, or bounds a wait by a time.
CLOCK = re.compile(
    r"Instant::now\(\)|\.elapsed\(\)|SystemTime::now\(\)|duration_since\(|\btimed\(|"
    r"\bbest_of_three\(|\bassert_growth\(|\brecv_timeout\(|\bwait_timeout\(|\bset_read_timeout\(|"
    r"\bset_write_timeout\(|\bconnect_timeout\(|\bperformance(_floor|_band)?\("
)
# The performance helpers of crates/una-cli/tests/common/timing.rs that warn before 1.0.0.
PERFORMANCE_HELPERS = re.compile(r"\b(assert_growth|performance|performance_floor|performance_band)\(")
TEST_FILES = re.compile(r"^crates/[^/]+/tests/.+\.rs$")


def root():
    return os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def die(message, code=2):
    print(f"time-policy: {message}", file=sys.stderr)
    sys.exit(code)


def read_table(base):
    """The rows of the table as (class, path, scope, note, line number); a malformed row is an
    error, never skipped."""
    rows, errors = [], []
    try:
        with open(os.path.join(base, TABLE), encoding="utf-8") as f:
            lines = f.read().splitlines()
    except OSError as e:
        die(f"cannot read {TABLE}: {e}")
    for number, line in enumerate(lines, 1):
        if not line.strip() or line.startswith("#"):
            continue
        fields = line.split("\t")
        if len(fields) != 4 or not all(fields[:3]):
            errors.append(f"{TABLE}:{number}: not class<TAB>path<TAB>scope<TAB>note")
            continue
        rows.append((fields[0], fields[1], fields[2], fields[3], number))
    return rows, errors


def classes_of(rows, path, test=None):
    """The classes of `test` of `path` (its own rows, else the file's `*` rows), or of the file."""
    if test is not None:
        own = sorted({c for c, p, s, _, _ in rows if p == path and s == test})
        if own:
            return own
    return sorted({c for c, p, s, _, _ in rows if p == path and s == "*"})


def strip_comments(text):
    """The text without its `//` comments (the doc comments name the helpers they describe)."""
    return "\n".join(re.sub(r"//.*$", "", line) for line in text.splitlines())


def test_functions(text):
    return set(re.findall(r"\bfn\s+([A-Za-z_][A-Za-z0-9_]*)\s*[(<]", text))


def tracked(base):
    out = subprocess.run(["git", "-C", base, "ls-files"], capture_output=True, text=True)
    if out.returncode != 0:
        die("git ls-files failed: " + out.stderr.strip())
    return out.stdout.splitlines()


def cmd_audit(base):
    rows, errors = read_table(base)
    for c, p, s, _, n in rows:
        if c not in CLASSES:
            errors.append(f"{TABLE}:{n}: unknown class {c} (one of {', '.join(CLASSES)})")
    every = set(tracked(base))
    files = sorted(p for p in every if TEST_FILES.match(p))
    texts = {}

    def text_of(p):
        if p not in texts:
            with open(os.path.join(base, p), encoding="utf-8") as f:
                texts[p] = strip_comments(f.read())
        return texts[p]

    timed = {p for p in files if CLOCK.search(text_of(p))}
    listed = {p for _, p, _, _, _ in rows}
    for p in sorted(timed - listed):
        errors.append(f"{p}: reads a clock or sets a deadline, and {TABLE} gives it no class (unclassified: blocking)")
    for c, p, s, _, n in rows:
        if p not in every:
            errors.append(f"{TABLE}:{n}: {p} is not a tracked file")
            continue
        if not p.endswith(".rs"):
            if s != "*":
                errors.append(f"{TABLE}:{n}: {p} is not Rust, so its scope is `*`")
            continue
        if not CLOCK.search(text_of(p)):
            errors.append(f"{TABLE}:{n}: {p} reads no clock and sets no deadline")
        if s != "*" and s not in test_functions(text_of(p)):
            errors.append(f"{TABLE}:{n}: {p} defines no function {s}")
        if not TEST_FILES.match(p) and s == "*":
            errors.append(f"{TABLE}:{n}: {p} is library source: name its test, not `*`")
    for p in files:
        if p.endswith("/common/timing.rs") or not PERFORMANCE_HELPERS.search(text_of(p)):
            continue
        if "performance" not in classes_of(rows, p):
            errors.append(f"{p}: calls a performance helper (it warns before 1.0.0) but is not classed performance")
    if errors:
        for e in errors:
            print(f"time-policy: audit: {e}")
        print(f"time-policy: audit: FAIL ({len(errors)} problems)")
        return 1
    counts = {c: len({p for cc, p, _, _, _ in rows if cc == c}) for c in CLASSES}
    print(f"time-policy: audit: PASS ({len(timed)} time-based test files; files by class: "
          + ", ".join(f"{c} {counts[c]}" for c in CLASSES) + ")")
    return 0


RESULT = re.compile(r"^test result: FAILED\. (\d+) passed; (\d+) failed;")
FAILED = re.compile(r"^test ([A-Za-z_][A-Za-z0-9_:]*) \.\.\. FAILED$")
SIGNAL = re.compile(r"signal: \d+|SIGSEGV|SIGKILL|SIGABRT|SIGBUS|process didn't exit successfully: .*\(signal")


def judge_noisy(rows, path, text, output):
    """The tests of `path` whose failure in `output` is only a warning, or None when the failure
    is not (only) such: see the module's documentation."""
    if "timing-channel" not in classes_of(rows, path):
        return None
    results = [m for m in (RESULT.match(l) for l in output.splitlines()) if m]
    if len(results) != 1:
        return None
    failed_count = int(results[0].group(2))
    names = []
    for line in output.splitlines():
        if SIGNAL.search(line):
            return None
        m = FAILED.match(line)
        if m and m.group(1) not in names:
            names.append(m.group(1))
    if failed_count == 0 or len(names) != failed_count:
        return None
    functions = test_functions(strip_comments(text))
    for name in names:
        if name not in functions or "timing-channel" not in classes_of(rows, path, name):
            return None
    return names


def cmd_noisy_run(base, path, command):
    if not command:
        die("noisy-run needs a command after --")
    noisy = os.environ.get("UNA_TIME_CHANNEL_NOISY", "") == "1"
    if not noisy:
        os.execvp(command[0], command)
    proc = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    lines = []
    for raw in proc.stdout:
        sys.stdout.buffer.write(raw)
        sys.stdout.flush()
        lines.append(raw.decode("utf-8", "replace").rstrip("\n"))
    status = proc.wait()
    if status == 0:
        return 0
    rows, errors = read_table(base)
    try:
        with open(os.path.join(base, path), encoding="utf-8") as f:
            text = f.read()
    except OSError:
        text = None
    names = None if errors or text is None else judge_noisy(rows, path, text, "\n".join(lines))
    if names is None:
        print(f"time-policy: the failure of {path} is not only timing-channel tests on a noisy runner: it stays a failure")
        return status if status > 0 else 1
    for name in names:
        print(f"time-policy: WARN timing-channel {path}::{name} (noisy runner, needs the quiet-Mac confirmation, #2827)")
    return 0


def phase(base):
    try:
        with open(os.path.join(base, "Cargo.toml"), encoding="utf-8") as f:
            text = f.read()
    except OSError as e:
        die(f"cannot read Cargo.toml: {e}")
    m = re.search(r'^\[workspace\.package\][^\[]*?^version\s*=\s*"([^"]+)"', text, re.M | re.S)
    if not m:
        die("Cargo.toml has no [workspace.package] version")
    return "warn" if m.group(1).split(".")[0] == "0" else "block"


def main(argv):
    base = os.environ.get("UNA_TIME_POLICY_ROOT") or root()
    if not argv:
        die("usage: scripts/time-policy.py classes PATH [TEST] | audit | noisy-run --file PATH -- COMMAND... | phase")
    cmd, rest = argv[0], argv[1:]
    if cmd == "classes" and len(rest) in (1, 2):
        rows, errors = read_table(base)
        if errors:
            die("; ".join(errors))
        found = classes_of(rows, rest[0], rest[1] if len(rest) == 2 else None)
        for c in found:
            print(c)
        return 0 if found else 1
    if cmd == "audit" and not rest:
        return cmd_audit(base)
    if cmd == "noisy-run" and len(rest) >= 3 and rest[0] == "--file" and "--" in rest:
        i = rest.index("--")
        if i != 2:
            die("usage: noisy-run --file PATH -- COMMAND...")
        return cmd_noisy_run(base, rest[1], rest[3:])
    if cmd == "phase" and not rest:
        print(phase(base))
        return 0
    die("usage: scripts/time-policy.py classes PATH [TEST] | audit | noisy-run --file PATH -- COMMAND... | phase")


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
