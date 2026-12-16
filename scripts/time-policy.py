#!/usr/bin/env python3
"""The policy of time-based checks (Owner decision 61, #2827; docs/release-gates.md §2
"Time-based checks"). Python 3, standard library only.

Every check whose verdict reads a clock has one class in scripts/time-checks.tsv:

  performance     a duration budget, a scaling bound, a throughput floor: it measures speed.
                  Until the workspace reaches 1.0.0 it warns over its limit and fails only at 3
                  times it (crates/una-cli/tests/common/timing.rs, and the hunt's budget in
                  scripts/security-hunt/hunt/gate.py); from 1.0.0 it fails at its limit.
  timing-channel  a statistical oracle of whether time depends on a secret: security. It always
                  fails on the quiet Mac. On a GitHub-hosted runner a failure of one of its tests
                  that is only an oracle's verdict needs an x86-64 confirmation (Owner decision
                  67): the test runs twice more alone on the same runner, and the failure is a
                  warning only when it passes both, 2 of 3. The `linux` gate of
                  scripts/release-gates.sh then also needs the quiet Mac: it passes with the
                  warning only when the `timing-channels` gate of the same run passed that test,
                  fails when it failed it (confirmed, red, a security card), and could not run
                  otherwise. Neither confirmation alone is a PASS.
                  From 2026-12-12 (Owner decision 92) a test of scripts/time-channel-record.tsv
                  that fails on its verdict alone on a hosted runner and does not pass 2 of 3 is
                  recorded (RECORD), not failed: the quiet Mac's timing-channels gate decides.
  hard-timeout    a guard against a hang or a runaway (a watchdog, a deadline that only a hang
                  reaches, a job's time limit): it always fails.

A check with no class stays blocking: nothing here softens it (fail closed). The table's rows are
`class<TAB>path<TAB>scope<TAB>note`: path a file of the repository, scope `*` (every time-based
check of the file) or a test function's name (that test alone, which then takes this class
instead of the file's). A file may have rows of several classes. A file of crates/*/src is
product code with unit tests in it: its rows name a test, never `*`.

  classes PATH [TEST]  Prints the classes of PATH (or of its TEST), one per line; exit 1 when none.
  audit                Fails, naming each, on a test file of crates/*/tests that reads a clock or
                       sets a deadline and has no row; on a unit test of crates/*/src (a `#[test]`
                       function) that does and has no row of its own; on test code of
                       crates/*/src that does outside its tests and whose file has no row; on a
                       row whose file does not exist or does not read one; on a file that calls a
                       performance helper and is not classed performance, or is not a test file of
                       crates/*/tests (the helpers soften a failure, so only those may call them);
                       on a row of an unknown class; and on a test named in a row that its file
                       does not define.
  noisy-run --file PATH -- COMMAND...
                       Runs COMMAND (a `cargo test` of the test file PATH, under `--nocapture` or
                       not), its output passed through. Exit 0 when it passes. A failure is only a
                       warning when UNA_TIME_CHANNEL_NOISY is 1 on a GitHub-hosted runner
                       (GITHUB_ACTIONS=true and RUNNER_ENVIRONMENT=github-hosted; elsewhere the
                       mark is ignored, and a line says so) and all of this holds of the output:
                       no line says a process was killed by a signal; it holds exactly one test
                       binary, PATH's (its `Running tests/FILE.rs` line); that binary printed one
                       `test result: FAILED. P passed; F failed; I ignored` line, the `failures:`
                       list of exactly F distinct names, each a test that started, and a start
                       line for P + F tests; each failing test is a test function of PATH classed
                       timing-channel (its own row, else the file's); and each panic in that test's
                       part of the output (from its start line, and its `---- NAME stdout ----`
                       block when the output was captured) has a message that begins
                       `timing-channel verdict:`, the prefix of the oracles' statistical verdicts
                       and of nothing else. Then each failing test runs twice more alone
                       (COMMAND, which must take test arguments after its `--`, with `--exact
                       NAME`), and a line `time-policy: RUNS timing-channel PATH::NAME=failed,R2,R3`
                       gives its three outcomes (`passed` only for an exit 0 whose one binary ran
                       that test alone, finished whole and failed nothing). When every one is
                       `failed,passed,passed` it prints one line `time-policy: WARN timing-channel
                       PATH::NAME (noisy runner: failed, then passed 2 runs alone, 2 of 3 on
                       x86-64, #2827)` a test and exits 0. Otherwise (Owner decision 92, 2026-12-12:
                       on a hosted runner the quiet Mac's verdict decides) each failing test that
                       did not pass both runs alone is recorded, not failed, when it is a row of
                       scripts/time-channel-record.tsv (an explicit allowlist, `path<TAB>test<TAB>
                       note`, never a pattern), and each of its failed runs, the first and any run
                       alone, failed on its verdict alone (for a run alone: one binary, PATH's,
                       finished whole, that test alone started and failed, every panic a verdict)
                       and printed no line that says `error` outside its verdict lines: a line
                       `time-policy: RECORD timing-channel PATH::NAME=failed,R2,R3 (hosted runner:
                       the quiet Mac decides, Owner decision 92)` a test, a WARN line for a test
                       that did pass both, and exit 0. Anything else exits with COMMAND's first
                       status (at least 1), a `not recorded:` line naming each reason. Without the
                       mark, or off a hosted runner, it is COMMAND, exactly.
  confirm --log LOG PATH::TEST...
                       Reads LOG, the log of the quiet Mac's `timing-channels` gate, and prints
                       one line a test: `confirmed PATH::TEST` when TEST is in the `failures:` list
                       of PATH's binary; `cleared PATH::TEST` (the Mac passed it; with the
                       runner's 2 of 3, decision 67, the failure is a warning) when LOG holds PATH's binary exactly
                       once, the binary's output is whole (as for noisy-run: one `test result:`
                       line, its `failures:` list and start lines agreeing with its counts), TEST
                       started in it, and TEST is not in its `failures:` list; otherwise
                       `missing PATH::TEST` (no log, no such binary, a binary that did not finish,
                       a test it did not reach).
  failed --log LOG      Prints the name of each test in the `failures:` lists of LOG, once.
  phase                Prints `warn` (performance checks warn: the workspace version is below
                       1.0.0) or `block`, from [workspace.package] of Cargo.toml.

Self-test: scripts/time-policy-test.py, on outputs that libtest printed
(scripts/time-policy-fixtures).
"""

import os
import re
import subprocess
import sys

CLASSES = ("performance", "timing-channel", "hard-timeout")
TABLE = "scripts/time-checks.tsv"
# The timing-channel oracles whose verdicts a GitHub-hosted runner records instead of failing
# (Owner decision 92): one row `path<TAB>test<TAB>note` a test, never a pattern.
RECORD_TABLE = "scripts/time-channel-record.tsv"

# What makes a check time-based: it reads a clock (the processor clock of
# crates/una-cli/tests/common/cpu.rs included), or bounds a wait by a time.
CLOCK = re.compile(
    r"Instant::now\(\)|\.elapsed\(\)|SystemTime::now\(\)|duration_since\(|\btimed\(|"
    r"\bbest_of_three\(|\bassert_growth\(|\brecv_timeout\(|\bwait_timeout\(|\bset_read_timeout\(|"
    r"\bset_write_timeout\(|\bconnect_timeout\(|\bperformance(_floor|_band|_growth)?\(|\bcpu_output\(|"
    r"\bin_child\("
)
# The performance helpers of crates/una-cli/tests/common/timing.rs that warn before 1.0.0.
PERFORMANCE_HELPERS = re.compile(r"\b(assert_growth|performance|performance_floor|performance_band|performance_growth)\(")
TEST_FILES = re.compile(r"^crates/[^/]+/tests/.+\.rs$")
SOURCE_FILES = re.compile(r"^crates/[^/]+/src/(.+\.rs)$")
# A file of crates/*/src that is test code throughout: `tests.rs`, or a file under a `tests/`.
SOURCE_TESTS = re.compile(r"(^|/)tests(\.rs$|/)")
VERDICT = "timing-channel verdict:"
# A line of a failing test's output that says `error`, outside its verdict lines: not only a verdict.
ERROR_WORD = re.compile(r"\berror\b", re.IGNORECASE)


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


def read_record(base):
    """The allowlist of Owner decision 92 as a set of (path, test), and its errors: a malformed
    row, or a missing table, is an error, never skipped (the allowlist is then empty)."""
    allowed, errors = set(), []
    try:
        with open(os.path.join(base, RECORD_TABLE), encoding="utf-8") as f:
            lines = f.read().splitlines()
    except OSError as e:
        return set(), [f"cannot read {RECORD_TABLE}: {e}"]
    for number, line in enumerate(lines, 1):
        if not line.strip() or line.startswith("#"):
            continue
        fields = line.split("\t")
        if len(fields) != 3 or not all(fields) or not TEST_FILES.match(fields[0]) \
                or not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", fields[1]):
            errors.append(f"{RECORD_TABLE}:{number}: not path<TAB>test<TAB>note of a test of crates/*/tests")
            continue
        allowed.add((fields[0], fields[1]))
    return (set() if errors else allowed), errors


def classes_of(rows, path, test=None):
    """The classes of `test` of `path` (its own rows, else the file's `*` rows), or of the file."""
    if test is not None:
        own = sorted({c for c, p, s, _, _ in rows if p == path and s == test})
        if own:
            return own
    return sorted({c for c, p, s, _, _ in rows if p == path and s == "*"})


RAW_STRING = re.compile(r'b?r(#*)"')
CHAR = re.compile(r"b?'(?:\\(?:u\{[0-9a-fA-F]{1,6}\}|x[0-9a-fA-F]{2}|.)|[^\\'\n])'")


def code_only(text):
    """The Rust text without its comments (the doc comments name the helpers they describe) and
    with every string and character literal emptied (a literal can hold `//`, a brace, or a
    clock's name). Newlines are kept."""
    out, i, n = [], 0, len(text)
    while i < n:
        c = text[i]
        word = i > 0 and (text[i - 1].isalnum() or text[i - 1] == "_")
        if text.startswith("//", i):
            j = text.find("\n", i)
            i = n if j < 0 else j
            continue
        if text.startswith("/*", i):
            depth, j = 0, i
            while j < n:
                if text.startswith("/*", j):
                    depth, j = depth + 1, j + 2
                elif text.startswith("*/", j):
                    depth, j = depth - 1, j + 2
                    if depth == 0:
                        break
                else:
                    j += 1
            out.append("\n" * text.count("\n", i, j))
            i = j
            continue
        m = None if word else RAW_STRING.match(text, i)
        if m:
            end = '"' + m.group(1)
            j = text.find(end, m.end())
            j = n if j < 0 else j + len(end)
            out.append('""' + "\n" * text.count("\n", i, j))
            i = j
            continue
        if c == '"' or (c == "b" and not word and text.startswith('b"', i)):
            j = i + (2 if c == "b" else 1)
            while j < n and text[j] != '"':
                j += 2 if text[j] == "\\" else 1
            j += 1
            out.append('""' + "\n" * text.count("\n", i, j))
            i = j
            continue
        m = None if word else CHAR.match(text, i)
        if m:
            out.append("' '")
            i = m.end()
            continue
        out.append(c)
        i += 1
    return "".join(out)


def test_functions(code):
    return set(re.findall(r"\bfn\s+([A-Za-z_][A-Za-z0-9_]*)\s*[(<]", code))


def item_end(code, i):
    """The end of the item that starts at `i` of a `code_only` text: its matching `}`, or its `;`."""
    depth = 0
    for j in range(i, len(code)):
        c = code[j]
        if c == "{":
            depth += 1
        elif c == "}":
            depth -= 1
            if depth == 0:
                return j + 1
        elif c == ";" and depth == 0:
            return j + 1
    return len(code)


def unit_tests(code, whole):
    """The `#[test]` functions of a file of crates/*/src as (name, body), and its test code that
    reads a clock outside them (a helper of the tests): `whole` when the file is test code
    throughout, else its `#[cfg(test)]` items and its tests."""
    tests, spans = [], []
    for m in re.finditer(r"#\[test\]", code):
        end = item_end(code, m.end())
        name = re.search(r"\bfn\s+([A-Za-z_][A-Za-z0-9_]*)", code[m.end():end])
        if name:
            tests.append((name.group(1), code[m.start():end]))
            spans.append((m.start(), end))
    regions = [(0, len(code))] if whole else [
        (m.start(), item_end(code, m.end())) for m in re.finditer(r"#\[cfg\(test\)\]", code)] + spans
    outside = False
    for start, end in regions:
        for m in CLOCK.finditer(code, start, end):
            if not any(a <= m.start() < b for a, b in spans):
                outside = True
    return tests, outside, regions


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
    sources = sorted(p for p in every if SOURCE_FILES.match(p))
    texts = {}

    def code_of(p):
        if p not in texts:
            with open(os.path.join(base, p), encoding="utf-8") as f:
                texts[p] = code_only(f.read())
        return texts[p]

    def test_code(p):
        """What of `p` is test code: all of a test file, the test regions of a source file."""
        m = SOURCE_FILES.match(p)
        if not m:
            return code_of(p)
        _, _, regions = unit_tests(code_of(p), bool(SOURCE_TESTS.search(m.group(1))))
        return "\n".join(code_of(p)[a:b] for a, b in regions)

    timed = {p for p in files if CLOCK.search(code_of(p))}
    listed = {p for _, p, _, _, _ in rows}
    for p in sorted(timed - listed):
        errors.append(f"{p}: reads a clock or sets a deadline, and {TABLE} gives it no class (unclassified: blocking)")
    timed_units = 0
    for p in sources:
        whole = bool(SOURCE_TESTS.search(SOURCE_FILES.match(p).group(1)))
        if not whole and "#[test]" not in code_of(p) and "#[cfg(test)]" not in code_of(p):
            continue
        tests, outside, _ = unit_tests(code_of(p), whole)
        for name, body in tests:
            if not CLOCK.search(body):
                continue
            timed_units += 1
            if not any(pp == p and s == name for _, pp, s, _, _ in rows):
                errors.append(f"{p}: the unit test {name} reads a clock or sets a deadline, and {TABLE} "
                              "gives it no row (unclassified: blocking)")
        if outside and p not in listed:
            errors.append(f"{p}: its test code reads a clock or sets a deadline outside a #[test] function, and "
                          f"{TABLE} gives the tests that use it no row (unclassified: blocking)")
    for c, p, s, _, n in rows:
        if p not in every:
            errors.append(f"{TABLE}:{n}: {p} is not a tracked file")
            continue
        if not p.endswith(".rs"):
            if s != "*":
                errors.append(f"{TABLE}:{n}: {p} is not Rust, so its scope is `*`")
            continue
        if not CLOCK.search(test_code(p)):
            errors.append(f"{TABLE}:{n}: {p} reads no clock and sets no deadline in its tests")
        if s != "*" and s not in test_functions(code_of(p)):
            errors.append(f"{TABLE}:{n}: {p} defines no function {s}")
        if not TEST_FILES.match(p) and s == "*":
            errors.append(f"{TABLE}:{n}: {p} is library source: name its test, not `*`")
    for p in sorted(every):
        if not p.endswith(".rs") or not p.startswith("crates/") or p.endswith("/common/timing.rs"):
            continue
        if not PERFORMANCE_HELPERS.search(code_of(p)):
            continue
        if not TEST_FILES.match(p):
            errors.append(f"{p}: calls a performance helper outside crates/*/tests (refused: the helpers turn a "
                          "failure into a warning before 1.0.0)")
        elif "performance" not in classes_of(rows, p):
            errors.append(f"{p}: calls a performance helper (it warns before 1.0.0) but is not classed performance")
    # The allowlist of Owner decision 92: each row a test function of a tracked test file, which
    # the table classes timing-channel.
    allowed, record_errors = read_record(base)
    errors.extend(f"audit of {RECORD_TABLE}: {e}" for e in record_errors)
    for p, s in sorted(allowed):
        if p not in every:
            errors.append(f"{RECORD_TABLE}: {p} is not a tracked file")
        elif s not in test_functions(code_of(p)):
            errors.append(f"{RECORD_TABLE}: {p} defines no function {s}")
        elif classes_of(rows, p, s) != ["timing-channel"]:
            errors.append(f"{RECORD_TABLE}: {p}::{s} is not classed timing-channel alone in {TABLE}")
    if errors:
        for e in errors:
            print(f"time-policy: audit: {e}")
        print(f"time-policy: audit: FAIL ({len(errors)} problems)")
        return 1
    counts = {c: len({p for cc, p, _, _, _ in rows if cc == c}) for c in CLASSES}
    print(f"time-policy: audit: PASS ({len(timed)} time-based test files, {timed_units} time-based unit tests "
          "of crates/*/src; files by class: " + ", ".join(f"{c} {counts[c]}" for c in CLASSES) + ")")
    return 0


# What libtest and cargo print, per test binary. Under `--nocapture` a test's output follows its
# start line `test NAME ... ` and its `ok`/`FAILED` comes on a later line; captured, the output of
# a failing test is in its `---- NAME stdout ----` block. Either way the binary ends with the
# `failures:` list (between the second `failures:` line and `test result:`) and its counts.
RUNNING = re.compile(r"^\s*Running (\S+) \(([^)]*)\)\s*$")
START = re.compile(r"^test ([A-Za-z_][A-Za-z0-9_:]*) \.\.\.(?: |$)")
RESULT = re.compile(r"^test result: (ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored;")
BLOCK = re.compile(r"^---- ([A-Za-z_][A-Za-z0-9_:]*) stdout ----$")
LISTED = re.compile(r"^    ([A-Za-z_][A-Za-z0-9_:]*)$")
PANIC = re.compile(r"thread '[^']*'(?: \(\d+\))? panicked at ")
SIGNAL = re.compile(r"signal: \d+|SIGSEGV|SIGKILL|SIGABRT|SIGBUS|process didn't exit successfully: .*\(signal")
NAMED = re.compile(r"(crates/[A-Za-z0-9_.-]+/tests/[A-Za-z0-9_./-]+\.rs)::([A-Za-z_][A-Za-z0-9_]*)")


class Binary:
    """One test binary's part of a cargo log."""

    def __init__(self, source):
        self.source = source  # tests/FILE.rs, relative to its package
        self.started, self.skipped, self.results, self.failures = [], [], [], []
        self.headers = 0
        self.text = {}  # test name -> its lines

    def whole(self):
        """Whether the binary finished and its output agrees with itself."""
        if len(self.results) != 1 or len(set(self.started)) != len(self.started):
            return False
        status, passed, failed, ignored = self.results[0]
        if passed + failed != len(self.started) or ignored != len(self.skipped):
            return False
        if failed == 0:
            return status == "ok" and self.headers == 0 and not self.failures
        return (status == "FAILED" and self.headers == 2 and len(self.failures) == failed
                and len(set(self.failures)) == failed and all(n in self.started for n in self.failures))

    def only_verdicts(self, name):
        """Whether every panic in the test's output is an oracle's verdict, and there is one."""
        lines = self.text.get(name, [])
        panics = [i for i, line in enumerate(lines) if PANIC.search(line)]
        return bool(panics) and all(i + 1 < len(lines) and lines[i + 1].startswith(VERDICT) for i in panics)

    def only_verdicts_strictly(self, name):
        """As `only_verdicts`, and no line of the test's output says `error` outside its verdict
        lines (Owner decision 92: what a hosted runner records is a verdict and nothing else)."""
        lines = self.text.get(name, [])
        return self.only_verdicts(name) and not any(
            ERROR_WORD.search(line) and not line.startswith(VERDICT) for line in lines)


def binaries(output):
    found, binary, current, listing = [], None, None, False
    for line in output.splitlines():
        m = RUNNING.match(line)
        if m:
            binary, current, listing = Binary(m.group(1)), None, False
            found.append(binary)
            continue
        if binary is None:
            continue
        m = RESULT.match(line)
        if m:
            binary.results.append((m.group(1), int(m.group(2)), int(m.group(3)), int(m.group(4))))
            current, listing = None, False
            continue
        if line == "failures:":
            binary.headers += 1
            current, listing = None, binary.headers == 2
            continue
        if listing:
            m = LISTED.match(line)
            if m:
                binary.failures.append(m.group(1))
                continue
            if not line.strip():
                continue
            listing = False
        m = BLOCK.match(line)
        if m and binary.headers == 1:
            current = m.group(1)
            binary.text.setdefault(current, [])
            continue
        m = START.match(line)
        if m and binary.headers == 0 and not binary.results:
            rest = line[m.end():]
            if rest.startswith("ignored"):
                binary.skipped.append(m.group(1))
                current = None
                continue
            current = m.group(1)
            binary.started.append(current)
            binary.text.setdefault(current, []).append(rest)
            continue
        if current is not None:
            binary.text[current].append(line)
    return found


def runs(source, path):
    """Whether the binary of `source` (tests/FILE.rs) is the test file `path` of a crate."""
    return re.fullmatch(r"crates/[^/]+/" + re.escape(source), path) is not None and source.startswith("tests/")


def judge_noisy(rows, path, text, output):
    """The tests of `path` whose failure in `output` is only a warning, or None when the failure
    is not (only) such: see the module's documentation."""
    if "timing-channel" not in classes_of(rows, path):
        return None
    if any(SIGNAL.search(line) for line in output.splitlines()):
        return None
    found = binaries(output)
    if len(found) != 1 or not runs(found[0].source, path) or not found[0].whole():
        return None
    binary = found[0]
    if not binary.failures:
        return None
    functions = test_functions(code_only(text))
    for name in binary.failures:
        if name not in functions or "timing-channel" not in classes_of(rows, path, name):
            return None
        if not binary.only_verdicts(name):
            return None
    return list(binary.failures)


def hosted_runner():
    return os.environ.get("GITHUB_ACTIONS") == "true" and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"


def cmd_noisy_run(base, path, command):
    if not command:
        die("noisy-run needs a command after --")
    noisy = os.environ.get("UNA_TIME_CHANNEL_NOISY", "") == "1"
    if noisy and not hosted_runner():
        print(f"time-policy: UNA_TIME_CHANNEL_NOISY=1 ignored: not a GitHub-hosted runner (GITHUB_ACTIONS="
              f"{os.environ.get('GITHUB_ACTIONS', '')}, RUNNER_ENVIRONMENT={os.environ.get('RUNNER_ENVIRONMENT', '')}); "
              f"a failure of {path} stays a failure (#2827)", flush=True)
        noisy = False
    if not noisy:
        os.execvp(command[0], command)
    status, lines = run_through(command)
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
        print(f"time-policy: the failure of {path} is not only timing-channel verdicts on a noisy runner: "
              "it stays a failure")
        return status if status > 0 else 1
    # Owner decision 67 (#2827): the verdict needs an x86-64 confirmation. Each failed test runs
    # twice more, alone, on this runner; it is a warning only when it passes both (2 of 3), and
    # each of its three outcomes is printed for the leg's manifest.
    if "--" not in command:
        print(f"time-policy: the command of {path} takes no test arguments, so its tests cannot run again alone: "
              "the failure stays a failure")
        return status if status > 0 else 1
    cleared = True
    runs, verdicts_only = {}, {}
    for name in names:
        outcomes = ["failed"]
        alone_verdicts = True
        for attempt in (2, 3):
            print(f"time-policy: run {attempt} of 3 of {path}::{name}, alone (#2827)", flush=True)
            again, output = run_through(command + ["--exact", name])
            if passed_alone(again, "\n".join(output), path, name):
                outcomes.append("passed")
            else:
                outcomes.append("failed")
                alone_verdicts = alone_verdicts and failed_alone_on_verdict(again, "\n".join(output), path, name)
        print(f"time-policy: RUNS timing-channel {path}::{name}={','.join(outcomes)} (#2827)")
        runs[name], verdicts_only[name] = ",".join(outcomes), alone_verdicts
        cleared = cleared and outcomes == ["failed", "passed", "passed"]
    if not cleared:
        # Owner decision 92: on a GitHub-hosted runner (only there is `noisy` set) a test that
        # did not pass 2 of 3 is recorded, not failed, when it is on the allowlist and every
        # failure of its three runs was its oracle's verdict alone; the quiet Mac decides.
        recorded = [name for name in names if runs[name] != "failed,passed,passed"]
        refusals = record_refusals(base, path, "\n".join(lines), recorded, verdicts_only)
        if refusals:
            for refusal in refusals:
                print(f"time-policy: not recorded: {refusal} (Owner decision 92)")
            print(f"time-policy: a timing-channel test of {path} failed again when it ran alone on this runner: "
                  "the failure stays a failure (Owner decision 67, #2827)")
            return status if status > 0 else 1
        for name in names:
            if name not in recorded:
                print(f"time-policy: WARN timing-channel {path}::{name} (noisy runner: failed, then passed 2 runs "
                      "alone, 2 of 3 on x86-64, #2827)")
        for name in recorded:
            print(f"time-policy: RECORD timing-channel {path}::{name}={runs[name]} (hosted runner: the quiet Mac "
                  "decides, Owner decision 92)")
        return 0
    for name in names:
        print(f"time-policy: WARN timing-channel {path}::{name} (noisy runner: failed, then passed 2 runs alone, "
              "2 of 3 on x86-64, #2827)")
    return 0


def run_through(command):
    """Runs `command`, its output passed through; gives its status and its lines."""
    proc = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    lines = []
    for raw in proc.stdout:
        sys.stdout.buffer.write(raw)
        sys.stdout.flush()
        lines.append(raw.decode("utf-8", "replace").rstrip("\n"))
    return proc.wait(), lines


def passed_alone(status, output, path, name):
    """Whether a run of `name` alone passed: exit 0, no signal, one binary (the file's) that
    finished whole, ran that test alone, and has no failure."""
    if status != 0 or any(SIGNAL.search(line) for line in output.splitlines()):
        return False
    found = binaries(output)
    return (len(found) == 1 and runs(found[0].source, path) and found[0].whole()
            and found[0].started == [name] and not found[0].failures)


def failed_alone_on_verdict(status, output, path, name):
    """Whether a run of `name` alone failed on its oracle's verdict and nothing else: a non-zero
    exit, no signal, one binary (the file's) that finished whole, ran that test alone and failed
    it, every panic of it a verdict, and no line of it saying `error` outside its verdict lines."""
    if status == 0 or any(SIGNAL.search(line) for line in output.splitlines()):
        return False
    found = binaries(output)
    return (len(found) == 1 and runs(found[0].source, path) and found[0].whole()
            and found[0].started == [name] and found[0].failures == [name]
            and found[0].only_verdicts_strictly(name))


def record_refusals(base, path, output, recorded, verdicts_only):
    """Why the tests `recorded` of `path` cannot be recorded under Owner decision 92, one reason
    each, or nothing when all can: each must be a row of the allowlist (no pattern), its failure
    in the first run (`output`, already judged by `judge_noisy`) its verdict alone with no
    `error` line, and each failed run alone the same (`verdicts_only`)."""
    allowed, errors = read_record(base)
    refusals = list(errors)
    found = binaries(output)
    binary = found[0] if len(found) == 1 else None
    for name in recorded:
        if (path, name) not in allowed:
            refusals.append(f"{path}::{name} is not a row of {RECORD_TABLE}")
        elif binary is None or not binary.only_verdicts_strictly(name):
            refusals.append(f"{path}::{name} printed a line with `error` outside its verdict lines")
        elif not verdicts_only[name]:
            refusals.append(f"{path}::{name} failed a run alone on something other than its verdict")
    return refusals


def cmd_failed(log):
    """The names of the tests that failed in a cargo log, each once, as each binary's `failures:`
    list gives them (whatever --nocapture did to the result lines)."""
    try:
        with open(log, encoding="utf-8", errors="replace") as f:
            found = binaries(f.read())
    except OSError:
        found = []
    seen = []
    for binary in found:
        for name in binary.failures:
            if name not in seen:
                seen.append(name)
                print(name)
    return 0


def cmd_confirm(log, tests):
    named = []
    for test in tests:
        m = NAMED.fullmatch(test)
        if not m:
            die(f"confirm: {test!r} is not PATH::TEST of a test file of crates/*/tests")
        named.append((test, m.group(1), m.group(2)))
    try:
        with open(log, encoding="utf-8", errors="replace") as f:
            found = binaries(f.read())
    except OSError:
        found = []
    for test, path, name in named:
        mine = [b for b in found if runs(b.source, path)]
        if any(name in b.failures for b in mine):
            state = "confirmed"
        elif len(mine) == 1 and mine[0].whole() and name in mine[0].started:
            state = "cleared"
        else:
            state = "missing"
        print(f"{state} {test}")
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


USAGE = ("usage: scripts/time-policy.py classes PATH [TEST] | audit | noisy-run --file PATH -- COMMAND... | "
         "confirm --log LOG PATH::TEST... | failed --log LOG | phase")


def main(argv):
    base = os.environ.get("UNA_TIME_POLICY_ROOT") or root()
    if not argv:
        die(USAGE)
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
    if cmd == "failed" and len(rest) == 2 and rest[0] == "--log":
        return cmd_failed(rest[1])
    if cmd == "confirm" and len(rest) >= 3 and rest[0] == "--log":
        return cmd_confirm(rest[1], rest[2:])
    if cmd == "phase" and not rest:
        print(phase(base))
        return 0
    die(USAGE)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
