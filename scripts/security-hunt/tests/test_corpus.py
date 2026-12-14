"""Tests of the hunt's regression corpus (#2877) that need no compiler.

    cd scripts/security-hunt && python3 -B -m unittest tests.test_corpus
"""

import json
import os
import re
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))

from hunt import corpus, gate  # noqa: E402
from hunt.sandbox import Run  # noqa: E402

REPO = os.path.realpath(os.path.join(os.path.dirname(__file__), "..", "..", ".."))
README = os.path.join(corpus.CORPUS, "README.md")


def readme_rows(marker):
    """The rows of a README table whose first cell is a name in backquotes and whose line
    contains `marker`."""
    with open(README, encoding="utf-8") as f:
        return [line for line in f if line.startswith("| `") and marker in line]


def check_doc(*errors):
    return json.dumps({"schema": "una.diagnostics/1", "diagnostics": [
        {"code": c, "severity": "error", "message": "m",
         "primary": {"file": f, "start": {"line": line, "col": col}}}
        for c, f, line, col in errors]})


def run_doc(status, errors=(), output=()):
    return json.dumps({"schema": "una.run/1", "tier": 1, "status": status, "output": list(output),
                       "failure": None, "trace": [], "diagnostics": [
                           {"code": c, "severity": "error", "message": "m",
                            "primary": {"file": f, "start": {"line": line, "col": col}}}
                           for c, f, line, col in errors]})


CHECK = {"name": "x", "card": "#1", "judge": "check", "args": [],
         "expect": {"verdict": "rejected", "errors": [["U4003", "src/srv.una", 39, 5]]}}
RUN = {"name": "y", "card": "#2", "judge": "run", "args": [],
       "expect": {"status": "rejected", "errors": [["U3012", "src/c.una", 12, 3]]}}
EXIT = {"name": "z", "card": "#3", "judge": "exit", "args": ["ita", "update"],
        "expect": {"exit": 2, "stderr": "does not parse"}}


class Corpus(unittest.TestCase):
    def setUp(self):
        self.cases = corpus.load_cases()

    def test_every_row_is_well_formed_and_matches_its_package(self):
        for case in self.cases:
            self.assertEqual(corpus.case_problems(case), [], case.get("name"))

    def test_the_packages_on_disk_are_the_rows(self):
        names = [c["name"] for c in self.cases]
        self.assertEqual(len(set(names)), len(names))
        on_disk = sorted(d for d in os.listdir(corpus.CORPUS)
                         if os.path.isdir(os.path.join(corpus.CORPUS, d)))
        self.assertEqual(on_disk, sorted(names))

    def test_no_case_in_editions_0_1_or_0_2(self):
        for case in self.cases:
            self.assertIn(case["edition"], ("0.3", "0.4", "0.5"), case["name"])

    def test_no_package_holds_what_a_run_writes(self):
        for case in self.cases:
            pkg = os.path.join(corpus.CORPUS, case["name"])
            for rel in corpus.package_files(pkg):
                self.assertFalse(rel.startswith(("out/", ".una/")) or rel.endswith(".pid"), rel)
            self.assertFalse(os.path.isdir(os.path.join(pkg, ".una")), case["name"])

    def test_a_readme_line_per_case_names_its_card(self):
        rows = {re.match(r"\| `([^`]+)`", line).group(1): line
                for line in readme_rows("|") if "tests/conformance" not in line}
        for case in self.cases:
            self.assertIn(case["name"], rows, f"{case['name']} has no README line")
            self.assertIn(case["card"], rows[case["name"]], case["name"])
            if case.get("advisory"):
                self.assertIn(case["advisory"], rows[case["name"]], case["name"])
        self.assertEqual(sorted(rows), sorted(c["name"] for c in self.cases))

    def test_every_equal_case_named_exists(self):
        rows = readme_rows("tests/conformance")
        self.assertTrue(rows)
        for line in rows:
            self.assertRegex(line, r"\| #\d+", line)
            for path in re.findall(r"`((?:tests/conformance|crates)/[^`]+)`", line):
                full = os.path.join(REPO, path)
                self.assertTrue(os.path.exists(full) or os.path.exists(full + ".una"), path)

    def test_every_case_can_tell_its_regression(self):
        self.assertEqual(corpus.canary_errors(self.cases), [])

    def test_the_digest_sees_every_byte_and_name(self):
        with tempfile.TemporaryDirectory() as d:
            os.makedirs(os.path.join(d, "src"))
            with open(os.path.join(d, "src", "m.una"), "w") as f:
                f.write("module m\n")
            first = corpus.digest(d)
            with open(os.path.join(d, "src", "m.una"), "w") as f:
                f.write("module n\n")
            self.assertNotEqual(corpus.digest(d), first)
            os.makedirs(os.path.join(d, ".una", "cache"))
            with open(os.path.join(d, ".una", "cache", "p.json"), "w") as f:
                f.write("{}")
            second = corpus.digest(d)
            os.rename(os.path.join(d, "src", "m.una"), os.path.join(d, "src", "n.una"))
            self.assertNotEqual(corpus.digest(d), second)

    def test_a_row_with_a_wrong_edition_or_digest_is_refused(self):
        case = dict(self.cases[0])
        self.assertEqual(corpus.case_problems(case), [])
        self.assertTrue(corpus.case_problems(dict(case, edition="0.2")))
        self.assertTrue(corpus.case_problems(dict(case, digest="0" * 64)))
        self.assertTrue(corpus.case_problems(dict(case, card="2877")))
        self.assertTrue(corpus.case_problems({k: v for k, v in case.items() if k != "expect"}))

    def test_the_gate_runs_the_corpus(self):
        self.assertIs(gate.corpus, corpus)
        with open(gate.__file__, encoding="utf-8") as f:
            self.assertIn("corpus.run_corpus(una, root)", f.read())


class Judges(unittest.TestCase):
    def test_check(self):
        ok = Run(1, check_doc(("U4003", "src/srv.una", 39, 5)), "", False, 0.1)
        self.assertEqual(corpus.judge_check(CHECK, ok)["kind"], "pass")
        back = Run(0, check_doc(), "", False, 0.1)
        self.assertEqual(corpus.judge_check(CHECK, back)["kind"], "finding")
        moved = Run(1, check_doc(("U4003", "src/srv.una", 40, 5)), "", False, 0.1)
        self.assertEqual(corpus.judge_check(CHECK, moved)["kind"], "error")
        more = Run(1, check_doc(("U4003", "src/srv.una", 39, 5), ("U4001", "src/srv.una", 1, 1)),
                   "", False, 0.1)
        self.assertEqual(corpus.judge_check(CHECK, more)["kind"], "error")
        self.assertEqual(corpus.judge_check(CHECK, Run(None, "", "", True, 60))["kind"], "error")
        self.assertEqual(corpus.judge_check(CHECK, Run(3, "", "panic", False, 1))["kind"], "error")

    def test_run(self):
        ok = Run(1, run_doc("rejected", [("U3012", "src/c.una", 12, 3)]), "", False, 0.1)
        self.assertEqual(corpus.judge_run(RUN, ok)["kind"], "pass")
        self.assertEqual(corpus.judge_run(RUN, Run(0, run_doc("ok"), "", False, 0.1))["kind"],
                         "finding")
        fault = Run(3, run_doc("aborted", [("U8001", "src/c.una", 4, 5)]), "", False, 0.1)
        self.assertEqual(corpus.judge_run(RUN, fault)["kind"], "finding")
        other = Run(1, run_doc("rejected", [("U3001", "src/c.una", 12, 3)]), "", False, 0.1)
        self.assertEqual(corpus.judge_run(RUN, other)["kind"], "error")
        clean = dict(RUN, expect={"status": "ok", "output": ["100"]})
        self.assertEqual(corpus.judge_run(clean, Run(0, run_doc("ok", output=["100"]), "", False,
                                                     0.1))["kind"], "pass")
        self.assertEqual(corpus.judge_run(clean, Run(0, run_doc("ok", output=["0"]), "", False,
                                                     0.1))["kind"], "error")
        self.assertEqual(corpus.judge_run(RUN, Run(0, "not json", "", False, 0.1))["kind"],
                         "error")

    def test_exit(self):
        ok = Run(2, "", "error: ita.una does not parse", False, 0.1)
        self.assertEqual(corpus.judge_exit(EXIT, ok)["kind"], "pass")
        self.assertEqual(corpus.judge_exit(EXIT, Run(1, "", "[U7008]", False, 0.1))["kind"],
                         "finding")
        self.assertEqual(corpus.judge_exit(EXIT, Run(2, "", "other", False, 0.1))["kind"],
                         "error")

    def test_the_commands(self):
        self.assertEqual(corpus.argv("una", CHECK)[:4], ["una", "--json", "check", "."])
        self.assertEqual(corpus.argv("una", RUN)[-1], ".")
        self.assertEqual(corpus.argv("una", EXIT), ["una", "ita", "update"])


if __name__ == "__main__":
    unittest.main()
