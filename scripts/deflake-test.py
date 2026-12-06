#!/usr/bin/env python3
"""The self-test of scripts/deflake.py (#2687): fixture repositories with a base commit and a change,
the selection and the bounds rule on them, the parsing of nextest's stress output, and the load
generator's stop. `crates/una-cli/tests/release_gates.rs` runs it; it needs git and python3 only.
"""

import os
import shutil
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPT = os.path.join(HERE, "deflake.py")
LIST = os.path.join(HERE, "deflake.txt")
sys.dont_write_bytecode = True
sys.path.insert(0, HERE)
import deflake  # noqa: E402

FAILURES = []


def check(cond, what):
    if not cond:
        FAILURES.append(what)
        print(f"FAIL: {what}")


def git(repo, *args):
    subprocess.run(["git", "-C", repo, *args], check=True, capture_output=True,
                   env={**os.environ, "GIT_AUTHOR_NAME": "t", "GIT_AUTHOR_EMAIL": "t@example.invalid",
                        "GIT_COMMITTER_NAME": "t", "GIT_COMMITTER_EMAIL": "t@example.invalid"})


def write(repo, files):
    for path, text in files.items():
        p = os.path.join(repo, path)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, "w", encoding="utf-8") as f:
            f.write(text)


def fixture(base, change, exclusive=""):
    """A repository whose `base` branch holds `base` and whose HEAD adds `change` on top."""
    repo = tempfile.mkdtemp(prefix="deflake-test.")
    git(repo, "init", "-q", "-b", "main")
    write(repo, {".config/nextest.toml": "[profile.default]\n", **base})
    for crate in {p.split("/")[1] for p in list(base) + list(change) if p.startswith("crates/")}:
        write(repo, {f"crates/{crate}/Cargo.toml": f'[package]\nname = "{crate}"\n'})
    git(repo, "add", "-A")
    git(repo, "commit", "-q", "-m", "base")
    git(repo, "branch", "base")
    write(repo, change)
    git(repo, "add", "-A")
    git(repo, "commit", "-q", "-m", "change")
    with open(os.path.join(repo, "exclusive.txt"), "w", encoding="utf-8") as f:
        f.write(exclusive)
    return repo


def run(repo, *args):
    env = {**os.environ, "UNA_GATE_ROOT": repo, "DEFLAKE_EXCLUSIVE_TESTS": os.path.join(repo, "exclusive.txt")}
    p = subprocess.run([sys.executable, "-I", SCRIPT, "--list", LIST, "--base", "base", *args],
                       capture_output=True, text=True, cwd=repo, env=env)
    return p.returncode, p.stdout + p.stderr


HTTP_BASE = """use std::time::{Duration, Instant};

fn get() -> (u8, Duration) {
    let started = Instant::now();
    (1, started.elapsed())
}

#[test]
fn a_request_meets_its_deadline() {
    let (_, took) = get();
    assert!(took >= Duration::from_millis(1));
}

#[test]
fn an_unchanged_test() {
    assert_eq!(1, 1);
}

fn helper() -> u8 {
    1
}

mod inner {
    #[test]
    fn a_nested_test() {
        assert_eq!(super::helper(), 1);
    }
}
"""


def test_selection():
    change = HTTP_BASE.replace("assert!(took >= Duration::from_millis(1));",
                               "assert!(took >= Duration::from_millis(1));\n    assert_eq!(1, 1);") \
        .replace("assert_eq!(super::helper(), 1);", "assert_eq!(super::helper(), 1); // changed") \
        .replace("fn helper() -> u8 {\n    1", "fn helper() -> u8 {\n    0 + 1")
    core_base = "#[cfg(test)]\nmod tests {\n    #[test]\n    fn parse_is_exact() {\n        assert_eq!(1, 1);\n        assert_eq!(2, 2);\n    }\n}\n"
    repo = fixture(
        {"crates/una-http/tests/resolve.rs": HTTP_BASE, "crates/una-core/src/text.rs": core_base},
        {"crates/una-http/tests/resolve.rs": change,
         # a removal only, in a test outside the areas: not selected
         "crates/una-core/src/text.rs": core_base.replace("        assert_eq!(2, 2);\n", ""),
         # a new test outside the area paths, selected by its name and by its body
         "crates/una-core/src/pool.rs": "#[cfg(test)]\nmod tests {\n    #[test]\n    fn workers_drain_the_queue() {}\n"
                                        "    #[test]\n    fn plain() { let t = std::thread::spawn(|| 1); t.join().unwrap(); }\n"
                                        "    #[test]\n    #[ignore = \"run by the nightly release gates\"]\n    fn a_timer_fires() {}\n}\n",
         })
    rc, out = run(repo, "select")
    check(rc == 0, f"select exits 0: {out}")
    check("crates/una-http/tests/resolve.rs:8 a_request_meets_its_deadline [path, name]" in out, f"a changed test in an area path: {out}")
    check("inner::a_nested_test [path]" in out, f"a nested module's test: {out}")
    check("an_unchanged_test" not in out, f"an unchanged test is not selected: {out}")
    check("parse_is_exact" not in out, f"a test outside the areas is not selected: {out}")
    check("tests::workers_drain_the_queue [name]" in out, f"selected by name: {out}")
    check("tests::plain [body]" in out, f"selected by body: {out}")
    check("tests::a_timer_fires [name] (class Q: ignored, not repeated)" in out, f"an ignored test is class Q: {out}")
    shutil.rmtree(repo)
    # the nextest identities
    ident = deflake.identity("/nonexistent", "crates/una-http/tests/resolve.rs")
    check(ident == ("una-http", "una-http::resolve", "test", []), f"identity of an integration test: {ident}")
    ident = deflake.identity("/nonexistent", "crates/una-rt/src/sched.rs")
    check(ident == ("una-rt", None, "lib", ["sched"]), f"identity of a unit test file: {ident}")
    fn = deflake.Fn("f", ["tests"], ["#[test]"], 1, 2, (0, 0))
    check(deflake.nextest_filter(ident, fn) == "(package(una-rt) & !kind(test) & !kind(bench) & test(=sched::tests::f))",
          "the filter of a unit test")


def bounds_case(added, expect_fail, why, path="crates/una-http/tests/resolve.rs", exclusive="", attrs="#[test]"):
    body = HTTP_BASE.replace("#[test]\nfn an_unchanged_test() {\n    assert_eq!(1, 1);\n}",
                             f"{attrs}\nfn an_unchanged_test() {{\n    let started = Instant::now();\n{added}\n    assert_eq!(1, 1);\n}}")
    repo = fixture({path: HTTP_BASE}, {path: body}, exclusive)
    rc, out = run(repo, "bounds")
    check((rc != 0) == expect_fail, f"bounds, {why}: exit {rc}: {out}")
    if expect_fail:
        check("ADR 0132" in out and "an_unchanged_test adds" in out, f"bounds, {why}: the message names the test and ADR 0132: {out}")
    shutil.rmtree(repo)


def test_bounds():
    bounds_case("    assert!(started.elapsed() < Duration::from_millis(450));", True, "an elapsed upper bound")
    bounds_case("    let took = started.elapsed();\n    assert!(\n        took < Duration::from_millis(450),\n        \"{took:?}\"\n    );", True,
                "a bound on a binding of elapsed, over several lines")
    bounds_case("    let (_, took) = get();\n    assert!(took < Duration::from_millis(150));", True, "a helper of the file that returns a duration")
    bounds_case("    let (_, t) = get();\n    let ratio = t.as_secs_f64() / 0.5;\n    assert!(3.0 > ratio);", True, "a ratio of wall times, reversed")
    bounds_case("    let (_, w) = timing::timed(|| 1);\n    timing::assert_growth(\"x\", &[1, 2], w, 1e-6, 4.0, |n| n as f64);", True, "a growth of wall times")
    bounds_case("    let fixed = timing::best_of_three(|| cpu::in_child(\"x\", \"1\"));\n    timing::assert_growth(\"x\", &[1, 2], fixed, 1e-6, 4.0, |n| n as f64);", False,
                "a growth of processor times")
    bounds_case("    assert!(started.elapsed() >= Duration::from_millis(300));", False, "a lower bound")
    bounds_case("    assert!(started.elapsed() < Duration::from_secs(60), \"hung\");", False, "a hang guard of 60 s")
    bounds_case("    assert!(started.elapsed().as_secs() < 240);", False, "a hang guard in seconds")
    bounds_case("    while started.elapsed().as_millis() < 5 {\n        assert!(started.elapsed() < Duration::from_millis(400));\n    }", False,
                "a poll to a deadline")
    bounds_case("    if started.elapsed() > Duration::from_millis(400) {\n        panic!(\"hung\");\n    }", False, "a guard that is not an assertion")
    bounds_case("    let virtual_wait = Duration::from_millis(3);\n    assert!(virtual_wait < Duration::from_millis(5)); // deflake: not wall time", False,
                "the marker")
    bounds_case("    let n = 3;\n    assert!(n < 5);", False, "a bound on a count")
    bounds_case("    assert!(started.elapsed() < Duration::from_millis(450));", False, "a quiet file",
                path="crates/una-cli/tests/timing_channels.rs")
    bounds_case("    assert!(started.elapsed() < Duration::from_millis(450));", False, "an ignored test",
                attrs="#[test]\n#[ignore = \"std timing scaling: run by the nightly release gates\"]")
    bounds_case("    assert!(started.elapsed() < Duration::from_millis(450));", False, "a test of an exclusive group",
                exclusive="una-http::resolve an_unchanged_test\n")
    # a bound that was there before the change is not new
    repo = fixture({"crates/una-http/tests/resolve.rs": HTTP_BASE.replace("assert_eq!(1, 1);\n}", "assert!(get().1 < Duration::from_millis(5));\n}", 1)},
                   {"crates/una-http/tests/resolve.rs": HTTP_BASE.replace("assert_eq!(1, 1);\n}", "assert!(get().1 < Duration::from_millis(5));\n    let _ = 1;\n}", 1)})
    rc, out = run(repo, "bounds")
    check(rc == 0, f"bounds, an old bound in a changed test is not new: {out}")
    shutil.rmtree(repo)


def test_parsing():
    m = deflake.STATUS.match("        FAIL [   0.734s] [7/20] (1/1) una-http::resolve hung_lookups_never_delay")
    check(m and m.group(1) == "FAIL" and m.group(2) == "7" and m.group(3) == "20" and m.group(4) == "una-http::resolve"
          and m.group(5) == "hung_lookups_never_delay", "a failing line of a stress run")
    m = deflake.STATUS.match("        FAIL [   0.090s] [ 1/20] (1/1) una-rt sched::tests::a_turn")
    check(m and m.group(2) == "1" and m.group(4) == "una-rt" and m.group(5) == "sched::tests::a_turn",
          "a failing line whose repetition is padded")
    m = deflake.STATUS.match("        PASS [   0.740s] [1/3] una-http::resolve some_test")
    check(m and m.group(1) == "PASS" and m.group(4) == "una-http::resolve", "a passing line without a counter")
    m = deflake.ITERATION.search(" Stress test [   0.866s] iteration 2/3: 1 test run: 1 passed, 0 skipped")
    check(m and m.group(1) == "2" and m.group(2) == "3" and deflake.completed(m.group(3)), "the end of an iteration")
    m = deflake.ITERATION.search(" Stress test [   0.003s] iteration 28/50: 0/2 tests run: 0 passed, 403 skipped")
    check(m and not deflake.completed(m.group(3)), "an iteration the time box cut")
    toks, _ = deflake.lex('fn a() { let s = r#"}"#; let c = \'}\'; let l: &\'static str = "{"; /* } */ }\nfn b() {}\n')
    names = [f.name for f in deflake.items(toks)]
    check(names == ["a", "b"], f"strings, characters, lifetimes and comments do not break the braces: {names}")


def tally(lines, cut_at=None):
    t = deflake.Tally()
    for i, ln in enumerate(lines):
        t.feed(ln, cut_at is not None and i >= cut_at)
    return t


def test_cut():
    # PR #2724 (#2725): repetition 8 cut mid-test by the time box; nextest counts the SIGINT as failed
    ok = "        PASS [   2.456s] [ 7/20] (1/1) una-cli::serve_runs a_script_runs"
    end7 = " Stress test [  20.598s] iteration 7/20: 6 tests run: 6 passed, 13 skipped"
    pass8 = "        PASS [   4.383s] [ 8/20] (5/6) una-cli::serve_runs the_hard_stop_ends_a_run"
    cancel = "  Cancelling due to interrupt: 1 test still running"
    sigint8 = "      SIGINT [  15.416s] [ 8/20] (6/6) una-cli::serve_runs a_script_runs_through_the_flags"
    end8 = " Stress test [  15.556s] iteration 8/20: 6 tests run: 5 passed, 1 failed, 13 skipped"
    t = tally([ok, end7, pass8, cancel, sigint8, end8], cut_at=3)
    check(not t.failures and not t.failed_iterations and t.cut_iterations == [8] and t.done == 7,
          f"a repetition the time box cut mid-test is cut, not failed: {t.__dict__}")
    fail8 = "        FAIL [   3.100s] [ 8/20] (4/6) una-cli::serve_runs a_trace_that_fails"
    t = tally([ok, end7, fail8, pass8, cancel, sigint8,
               " Stress test [  15.556s] iteration 8/20: 6 tests run: 4 passed, 2 failed, 13 skipped"], cut_at=4)
    check(t.failures and t.failures[0][2] == 8, f"a test that failed before the cut still fails: {t.__dict__}")
    t = tally([ok, end7, pass8, cancel, sigint8,
               " Stress test [  15.556s] iteration 8/20: 6 tests run: 4 passed, 2 failed, 13 skipped"], cut_at=3)
    check(t.failed_iterations == [8], f"more failed tests than the box interrupted still fail: {t.__dict__}")
    fail_after = "        FAIL [  15.400s] [ 8/20] (6/6) una-cli::serve_runs a_script_runs_through_the_flags"
    t = tally([ok, end7, pass8, cancel, fail_after, end8], cut_at=3)
    check(t.failures, f"a FAIL line after the cut is still a failure: {t.__dict__}")
    t = tally([ok, end7, pass8, sigint8, end8])
    check(t.failed_iterations == [8] and not t.cut_iterations,
          f"a test killed by SIGINT with no time box cut is a failure: {t.__dict__}")
    t = tally([ok, end7, cancel, " Stress test [   0.003s] iteration 8/20: 0/6 tests run: 0 passed, 13 skipped"], cut_at=2)
    check(not t.failed_iterations and t.cut_iterations == [8] and t.done == 7,
          f"a repetition cut before any test is cut: {t.__dict__}")


def test_load():
    tmp = tempfile.mkdtemp(prefix="deflake-load.")
    os.environ["DEFLAKE_LOAD_CPU"], os.environ["DEFLAKE_LOAD_IO"] = "1", "1"
    load = deflake.Load(60, tmp)
    pids = [p.pid for p in load.procs]
    time.sleep(0.5)
    check(all(p.poll() is None for p in load.procs), "the load runs")
    load.stop()
    alive = []
    for pid in pids:
        try:
            os.kill(pid, 0)
            alive.append(pid)
        except OSError:
            pass
    check(not alive, f"the load stops: {alive}")
    shutil.rmtree(tmp, ignore_errors=True)


test_selection()
test_bounds()
test_parsing()
test_cut()
test_load()
if FAILURES:
    print(f"deflake-test: {len(FAILURES)} failure(s)")
    sys.exit(1)
print("deflake-test: PASS")
