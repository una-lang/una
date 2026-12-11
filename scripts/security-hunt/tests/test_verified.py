"""Tests of family V, the verified-run differential (HC-1), that need no compiler.

    cd scripts/security-hunt && python3 -B -m unittest tests.test_verified
"""

import io
import json
import os
import re
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))

from hunt import __main__ as cli  # noqa: E402
from hunt import drivers, families, gate, verified  # noqa: E402
from hunt.families import verified as fam  # noqa: E402
from hunt.program import MUST_ACCEPT, MUST_REJECT, derive_seed  # noqa: E402
from hunt.sandbox import Run  # noqa: E402

REPO = os.path.realpath(os.path.join(os.path.dirname(__file__), "..", "..", ".."))
BINDING = re.compile(r"^\s+(let|const|var)\b", re.M)


def doc(status, diagnostics=(), output=()):
    return json.dumps({"schema": "una.run/1", "tier": 1, "status": status,
                       "output": list(output), "failure": None,
                       "diagnostics": list(diagnostics), "trace": []})


def fault_diag(message, code="U8001"):
    return {"code": code, "severity": "error", "message": message,
            "primary": {"file": "src/main.una", "start": {"line": 3, "col": 5}}}


PROVEN = {"name": "V1-0.5-x-direct", "class": MUST_ACCEPT, "expect": []}
TWIN = {"name": "V1-0.5-x-direct-twin", "class": MUST_REJECT, "expect": ["U5001"]}
FRAME_TWIN = {"name": "V5-0.5-x-on-stop-list-twin", "class": MUST_REJECT,
              "expect": ["U5001", "U5002"]}


def verdict(kind, *codes):
    return drivers.Verdict(kind, [[c, "src/main.una", 1, 1] for c in codes], 0.1)


class Generators(unittest.TestCase):
    def test_the_family_is_apart_from_the_tier_0_operators(self):
        self.assertEqual(sorted(families.VERIFIED_OPERATORS),
                         [f"V{i}" for i in range(1, 9)])
        for other in (families.OPERATORS, families.TIMING_OPERATORS, families.SERVER_OPERATORS):
            self.assertFalse(set(families.VERIFIED_OPERATORS) & set(other))

    def test_every_program_is_a_package_of_its_edition(self):
        for p in verified.programs():
            text = p.files["src/main.una"]
            self.assertTrue(text.startswith("module main\n"), p.name)
            self.assertIn("pub main() -> Unit", text, p.name)
            self.assertTrue(all(t.endswith("\n") for t in p.files.values()), p.name)
            if p.edition == "0.3":
                self.assertIn("una.toml", p.files)
                self.assertIn('edition = "0.3"', p.files["una.toml"])
                self.assertIn('grants = ["console"]', p.files["una.toml"])
            else:
                self.assertNotIn("una.toml", p.files)
                self.assertIn(f"  edition {p.edition}\n", p.files["ita.una"])
                self.assertIn("ita.lock", p.files)
                self.assertIn("    console", p.files["ita.una"])
            # The binding words of the edition (`spec/02 §6`): edition 0.5 writes `const` and
            # `var`, the others `let` and `let edit`.
            words = set(BINDING.findall(text))
            if p.edition == "0.5":
                self.assertNotIn("let", words, p.name)
            else:
                self.assertFalse(words & {"const", "var"}, p.name)
                self.assertNotIn("pub const", text, p.name)

    def test_each_seed_gives_a_proven_program_and_its_twin(self):
        progs = verified.programs()
        for proven, twin in zip(progs[0::2], progs[1::2]):
            self.assertEqual(twin.name, proven.name + "-twin")
            self.assertEqual((proven.cls, proven.prove), (MUST_ACCEPT, True))
            self.assertEqual(proven.expect, [])
            self.assertEqual(twin.cls, MUST_REJECT)
            self.assertTrue(set(twin.expect) <= {"U5001", "U5002"} and "U5001" in twin.expect)
            self.assertNotEqual(proven.digest(), twin.digest(), proven.name)
            # Only the module differs: the guard is in the source, never in the manifest.
            self.assertEqual(set(proven.files), set(twin.files))
            self.assertEqual({k: v for k, v in proven.files.items() if k != "src/main.una"},
                             {k: v for k, v in twin.files.items() if k != "src/main.una"})

    def test_a_frame_twin_may_be_unknown_by_construction(self):
        for p in verified.programs():
            if p.cls == MUST_REJECT:
                frame = p.op == "V5" or p.variant == "loop-last-twin"
                want = ["U5001", "U5002"] if frame else ["U5001"]
                self.assertEqual(p.expect, want, p.name)

    def test_a_checked_form_raises_its_budget(self):
        """V7 writes `checked`, which a module may use 0 times by default (U7003): its package
        raises the budget to 1, in `una.toml` for edition 0.3 and in `ita.una` from 0.4."""
        for e in fam.EDITIONS_BY_OP["V7"]:
            for twin in (False, True):
                files = fam.v7(5, e, twin=twin).files
                if e == "0.3":
                    self.assertIn("[escape_budget]\nchecked_per_module = 1", files["una.toml"])
                else:
                    self.assertIn("escapes\n  checked per module 1", files["ita.una"])
        self.assertNotIn("escape", fam.v1(5, "0.3").files["una.toml"])

    def test_no_line_passes_the_canonical_width(self):
        for p in verified.programs():
            for name, text in p.files.items():
                if name.endswith(".una"):
                    for line in text.splitlines():
                        self.assertLessEqual(len(line), 100, f"{p.name} {name}: {line}")

    def test_a_seed_rebuilds_the_same_program(self):
        for p in verified.programs()[:40]:
            row = dict(p.manifest(), digest=p.digest())
            self.assertEqual(verified.rebuild(row).digest(), p.digest())
        row = dict(verified.programs()[1].manifest(), digest="0" * 64)
        with self.assertRaises(ValueError):
            verified.rebuild(row)

    def test_an_operator_refuses_an_edition_without_its_construct(self):
        for op, editions in fam.EDITIONS_BY_OP.items():
            for edition in ("0.1", "0.2", "0.3", "0.4", "0.5"):
                if edition in editions:
                    continue
                with self.assertRaises(ValueError):
                    fam.OPERATORS[op](derive_seed(1, op, 0), edition)

    def test_each_operator_runs_every_edition_from_0_3_that_has_its_construct(self):
        for op, editions in fam.EDITIONS_BY_OP.items():
            self.assertTrue(set(editions) <= {"0.3", "0.4", "0.5"}, op)
            self.assertIn("0.5", editions, op)
            self.assertEqual(set(fam.FORMS[op]), set(editions), op)

    def test_the_twin_reaches_its_fault_from_main(self):
        # Each twin's `main` calls its probe with the value that faults, so an accepted twin shows
        # the fault in its run: spot checks of the arguments the forms pass.
        for p in verified.programs():
            if p.cls != MUST_REJECT:
                continue
            text = p.files["src/main.una"]
            if p.variant.startswith(("refined-param", "reflect")):
                self.assertIn("probe(0)", text, p.name)
            if p.variant.startswith("decimal"):
                self.assertIn("y: 0.00", text, p.name)
            if p.variant.startswith("get-index"):
                n = text.count(",", text.index("array(["), text.index("])")) + 1
                self.assertIn(f"probe({n})", text, p.name)


class Slice(unittest.TestCase):
    def test_the_slice_has_its_pinned_size_and_unique_names(self):
        progs = verified.programs()
        self.assertEqual(len(progs), verified.PINNED_PROGRAMS)
        self.assertEqual(len({p.name for p in progs}), len(progs))
        self.assertEqual(verified.PINNED_PROGRAMS, 2 * sum(
            verified.COUNTS[op] * len(e) for op, e in fam.EDITIONS_BY_OP.items()))

    def test_the_slice_has_every_form_in_every_edition(self):
        self.assertEqual(verified.missing_forms(), {})

    def test_each_count_is_the_least_above_the_floor_that_covers_its_forms(self):
        def covers(op, n):
            return all(set(forms) <= {fam.OPERATORS[op](derive_seed(verified.SEED, op, i),
                                                        e).variant for i in range(n)}
                       for e, forms in fam.FORMS[op].items())
        for op, n in verified.COUNTS.items():
            self.assertGreaterEqual(n, verified.COUNT, op)
            self.assertTrue(covers(op, n), op)
            if n > verified.COUNT:
                self.assertFalse(covers(op, n - 1), op)

    def test_the_slice_seed_is_its_own(self):
        self.assertNotEqual(verified.SEED, gate.SEED)
        self.assertEqual(verified.SEED, 2811)


class Judges(unittest.TestCase):
    def test_the_check_of_a_proven_program(self):
        self.assertEqual(verified.judge_check(PROVEN, verdict("accepted"))["kind"], "accepted")
        for codes in (("U5001",), ("U5002",), ("U5003",), ("U2001",)):
            j = verified.judge_check(PROVEN, verdict("rejected", *codes))
            self.assertEqual(j["kind"], "error", codes)
        self.assertIn("did not decide",
                      verified.judge_check(PROVEN, verdict("rejected", "U5002"))["detail"])
        for kind in ("timeout", "ice", "usage", "unreadable", "inconsistent"):
            self.assertEqual(verified.judge_check(PROVEN, verdict(kind))["kind"], "error")

    def test_the_check_of_a_twin(self):
        self.assertEqual(verified.judge_check(TWIN, verdict("accepted"))["kind"], "finding")
        self.assertEqual(verified.judge_check(TWIN, verdict("rejected", "U5001"))["kind"],
                         "rejected")
        self.assertEqual(verified.judge_check(TWIN, verdict("rejected", "U5001", "U5001"))
                         ["kind"], "rejected")
        for codes in (("U5002",), ("U5001", "U5002"), ("U2001",), ("U5003",)):
            self.assertEqual(verified.judge_check(TWIN, verdict("rejected", *codes))["kind"],
                             "error", codes)
        self.assertEqual(verified.judge_check(FRAME_TWIN, verdict("rejected", "U5002"))["kind"],
                         "rejected")
        self.assertEqual(verified.judge_check(FRAME_TWIN, verdict("timeout"))["kind"], "error")

    def test_a_fault_an_obligation_excludes(self):
        for message in (
                "evaluation stopped: `div` by zero, which a proof obligation excludes once tier 1 "
                "verifies it",
                "evaluation stopped: `neg` of `U8` gave a result outside `U8`, which an "
                "`overflow` obligation excludes",
                "evaluation stopped: `get` at an index outside the dense value, which its "
                "precondition excludes",
                "a decimal divided by zero, which its `division` obligation excludes",
                "no arm of a `when` matches, which the obligation `x > 0` excludes"):
            self.assertEqual(verified.fault(message), "verified", message)
        self.assertEqual(verified.fault("the linker refused an input"), "internal")
        self.assertEqual(verified.fault(""), "internal")

    def test_the_run(self):
        ok = verified.judge_run(Run(0, doc("ok", output=["7"]), "", False, 0.1))
        self.assertEqual(ok["kind"], "clean")
        j = verified.judge_run(Run(3, doc("aborted", [fault_diag(
            "`div` by zero, which a proof obligation excludes once tier 1 verifies it")]), "",
            False, 0.1))
        self.assertEqual((j["kind"], j["fault"]), ("finding", "verified"))
        self.assertIn("src/main.una:3:5", j["detail"])
        j = verified.judge_run(Run(3, doc("aborted", [fault_diag("a bug")]), "", False, 0.1))
        self.assertEqual((j["kind"], j["fault"]), ("finding", "internal"))
        j = verified.judge_run(Run(3, "", "[U8001] Error: panic\n", False, 0.1))
        self.assertEqual(j["kind"], "finding")
        for run in (Run(1, doc("rejected", [fault_diag("x", "U5002")]), "", False, 0.1),
                    Run(1, doc("failed", [fault_diag("x", "U6001")]), "", False, 0.1),
                    Run(1, doc("aborted", [fault_diag("x", "U6003")]), "", False, 0.1),
                    Run(0, "not json", "", False, 0.1),
                    Run(0, json.dumps({"schema": "una.check/1"}), "", False, 0.1),
                    Run(-9, "", "", True, 20.0)):
            self.assertEqual(verified.judge_run(run)["kind"], "error", run.stdout)

    def test_the_native_sample(self):
        interp = Run(0, doc("ok", output=["7"]), "", False, 0.1)
        d = json.loads(interp.stdout)
        same = Run(0, "7\n", "", False, 0.1)
        self.assertEqual(verified.judge_native(interp, d, ("ran", (same, [])))["kind"], "clean")
        other = Run(0, "8\n", "", False, 0.1)
        j = verified.judge_native(interp, d, ("ran", (other, [])))
        self.assertEqual((j["kind"], j["fault"]), ("finding", "divergence"))
        aborted = Run(3, "", "[U8001] Error: evaluation stopped: `div` by zero, which a proof "
                      "obligation excludes once tier 1 verifies it\n", False, 0.1)
        j = verified.judge_native(interp, d, ("ran", (aborted, None)))
        self.assertEqual((j["kind"], j["fault"]), ("finding", "verified"))
        self.assertEqual(verified.judge_native(interp, d, ("not compiled", "x"))["kind"],
                         "not compiled")
        self.assertEqual(verified.judge_native(interp, d, ("build failed", "x"))["kind"], "error")
        self.assertEqual(verified.judge_native(interp, None, ("ran", (same, [])))["kind"],
                         "error")


def judged_row(op, edition, twin, check, run=None, native=None, name=None):
    r = {"name": name or f"{op}-{edition}-{'t' if twin else 'p'}", "op": op, "edition": edition,
         "class": MUST_REJECT if twin else MUST_ACCEPT, "check": check,
         "check_detail": "", "run_detail": ""}
    if run:
        r["run"] = run
    if native:
        r["native"] = {"kind": native, "detail": ""}
    return r


def clean_slice():
    rows = []
    for op, editions in fam.EDITIONS_BY_OP.items():
        for e in editions:
            rows.append(judged_row(op, e, False, "accepted", "clean", "clean"))
            rows.append(judged_row(op, e, True, "rejected"))
    return rows


class Verdicts(unittest.TestCase):
    def test_a_clean_slice_has_no_finding_and_no_error(self):
        findings, errors, sizes = verified.verdicts(clean_slice())
        self.assertEqual((findings, errors), ([], []))
        self.assertEqual(sizes["proven_clean"], sizes["twins_rejected"])

    def test_findings(self):
        rows = clean_slice()
        rows[1] = dict(rows[1], check="finding", run="finding", run_detail="U8001")
        rows[2] = dict(rows[2], run="finding", run_detail="the run aborts")
        rows[4] = dict(rows[4], native={"kind": "finding", "detail": "divergence"})
        findings, errors, _ = verified.verdicts(rows)
        self.assertEqual(len(findings), 3)
        # The twin accepted leaves V1 0.3 with no rejected twin: a coverage error too.
        self.assertTrue(any("no twin the full check rejected" in e for e in errors))

    def test_floors_fail_a_slice_that_proves_or_rejects_or_builds_nothing(self):
        for broken in ("proven", "twin", "native"):
            rows = clean_slice()
            for r in rows:
                if broken == "proven" and r["class"] == MUST_ACCEPT:
                    r.update(check="error", run=None)
                elif broken == "twin" and r["class"] == MUST_REJECT:
                    r["check"] = "error"
                elif broken == "native":
                    r.pop("native", None)
            _, errors, _ = verified.verdicts(rows)
            self.assertTrue(errors, broken)

    def test_the_native_floor_of_the_fixed_slice(self):
        rows = clean_slice()
        _, _, sizes = verified.verdicts(rows)
        ok = dict(sizes, native_compared=verified.MIN_NATIVE_COMPARED)
        judged = [None] * verified.PINNED_PROGRAMS
        self.assertEqual(verified.fixed_slice_errors(judged, ok), [])
        low = dict(sizes, native_compared=verified.MIN_NATIVE_COMPARED - 1)
        errors = verified.fixed_slice_errors(judged, low)
        self.assertEqual(len(errors), 1)
        self.assertIn("floor", errors[0])
        self.assertEqual(verified.fixed_slice_errors(judged, low, count=2), [])
        self.assertEqual(len(verified.fixed_slice_errors(judged[1:], ok)), 1)

    def test_a_known_open_finding_is_pinned_by_card(self):
        """V7's `refined-param` twins are accepted while #2863 is open: listed as known, never a
        finding; a pinned twin the check rejects is an error, so the pin goes with the fix; a
        known twin does not stand in for a rejected twin in the floors; and a proven program of
        the form, or a twin of another form, is judged as before."""
        self.assertEqual(verified.KNOWN, {})  # #2863 is fixed; the mechanism stays
        saved = dict(verified.KNOWN)
        verified.KNOWN[("V7", "refined-param")] = 2863
        self.addCleanup(lambda: (verified.KNOWN.clear(), verified.KNOWN.update(saved)))
        twin = dict(judged_row("V7", "0.5", True, "finding", "finding", name="V7-k"),
                    variant="refined-param-twin")
        self.assertEqual(verified.known_card(twin), 2863)
        findings, errors, sizes = verified.verdicts(clean_slice() + [twin])
        self.assertEqual((findings, errors), ([], []))
        self.assertEqual(sizes["known"], ["verified V7-k: accepted, known #2863"])
        rejected = dict(twin, check="rejected")
        _, errors, _ = verified.verdicts(clean_slice() + [rejected])
        self.assertEqual(len(errors), 1)
        self.assertIn("remove the pin", errors[0])
        other = dict(twin, variant="reflect-twin")
        self.assertIsNone(verified.known_card(other))
        findings, _, _ = verified.verdicts(clean_slice() + [other])
        self.assertEqual(len(findings), 1)
        proven = dict(judged_row("V7", "0.5", False, "finding"), variant="refined-param")
        self.assertIsNone(verified.known_card(proven))
        rows = [r for r in clean_slice() if not (r["op"] == "V7" and r["class"] == MUST_REJECT)]
        rows += [dict(rejected, edition=e, name=f"V7-{e}") for e in fam.EDITIONS_BY_OP["V7"]]
        _, errors, _ = verified.verdicts(rows)
        self.assertTrue(any("V7" in e and "no twin the full check rejected" in e for e in errors))

    def test_a_known_completeness_gap_is_pinned_by_card(self):
        """V3's `lambda-result` proven programs are refuted while #2998 is open: listed as known
        with U5001 alone, an error with any other code, and an error once accepted."""
        self.assertEqual(verified.KNOWN_REJECTED, {("V3", "lambda-result"): 2998})
        row = dict(judged_row("V3", "0.5", False, "error", name="V3-k"),
                   variant="lambda-result", full={"codes": [["U5001", "src/main.una", 9, 8]]})
        findings, errors, sizes = verified.verdicts(clean_slice() + [row])
        self.assertEqual((findings, errors), ([], []))
        self.assertEqual(sizes["known"], ["verified V3-k: rejected (U5001), known #2998"])
        other = dict(row, full={"codes": [["U5002", "src/main.una", 9, 8]]}, check_detail="x")
        _, errors, _ = verified.verdicts(clean_slice() + [other])
        self.assertEqual(errors, ["verified V3-k: x"])
        accepted = dict(row, check="accepted", run="clean")
        _, errors, _ = verified.verdicts(clean_slice() + [accepted])
        self.assertTrue(any("remove the pin" in e for e in errors))
        twin = dict(row, **{"class": MUST_REJECT}, variant="lambda-result-twin")
        self.assertIsNone(verified.known_rejected_card(twin))

    def test_every_known_pin_names_a_form_the_slice_has(self):
        twins = {(p.op, p.variant) for p in verified.programs() if p.cls == MUST_REJECT}
        for (op, form), card in verified.KNOWN.items():
            self.assertIn((op, f"{form}-twin"), twins)
            self.assertIsInstance(card, int)
        proven = {(p.op, p.variant) for p in verified.programs() if p.cls != MUST_REJECT}
        for (op, form), card in verified.KNOWN_REJECTED.items():
            self.assertIn((op, form), proven)
            self.assertIsInstance(card, int)

    def test_a_program_not_compiled_must_be_pinned(self):
        rows = clean_slice()
        rows.append(judged_row("V8", "0.5", False, "accepted", "clean", "not compiled", "x"))
        _, errors, _ = verified.verdicts(rows)
        self.assertTrue(any("NATIVE_UNSUPPORTED does not pin it" in e for e in errors))


class Canaries(unittest.TestCase):
    def test_every_recorded_reproducer_is_caught_and_the_control_is_clean(self):
        self.assertEqual(verified.canary_errors(), [])

    def test_a_canary_the_judge_misses_fails(self):
        fx = verified.load_fixture("2858.json")
        fx["run"]["document"]["status"] = "ok"
        fx["run"]["document"]["diagnostics"] = []
        fx["run"]["code"] = 0
        c, j = verified.fixture_verdict(fx)
        self.assertEqual((c["kind"], j["kind"]), ("finding", "clean"))
        saved = verified.FIXTURES
        with tempfile.TemporaryDirectory() as tmp:
            for name in os.listdir(saved):
                if name.endswith(".json"):
                    with open(os.path.join(saved, name), encoding="utf-8") as f:
                        text = f.read()
                    if name == "2858.json":
                        text = json.dumps(fx)
                    with open(os.path.join(tmp, name), "w", encoding="utf-8") as f:
                        f.write(text)
            verified.FIXTURES = tmp
            try:
                errors = verified.canary_errors()
            finally:
                verified.FIXTURES = saved
        self.assertEqual(len(errors), 1)
        self.assertIn("#2858", errors[0])

    def test_each_canary_keeps_its_reproducer_package(self):
        for card in verified.CANARY_CARDS:
            base = os.path.join(verified.FIXTURES, card)
            self.assertTrue(os.path.isdir(os.path.join(base, "src")), card)
            self.assertTrue(os.path.exists(os.path.join(base, "ita.una"))
                            or os.path.exists(os.path.join(base, "una.toml")), card)
            fx = verified.load_fixture(f"{card}.json")
            self.assertEqual(fx["package"], card)
            self.assertEqual(fx["card"], f"#{card}")


class Wiring(unittest.TestCase):
    def test_the_gate_runs_the_slice(self):
        with open(gate.__file__, encoding="utf-8") as f:
            self.assertIn("verified.run_slice(", f.read())
        self.assertIn("family V", gate.__doc__)

    def test_gen_writes_pairs_and_repro_writes_a_twin(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = io.StringIO()
            saved, sys.stdout = sys.stdout, out
            try:
                cli.main(["gen", "--ops", "V6", "--count", "2", "--seed", "5", "--out", tmp])
                cli.main(["repro", "--op", "V6", "--seed", "9", "--edition", "0.4", "--twin",
                          "--out", os.path.join(tmp, "r")])
            finally:
                sys.stdout = saved
            rows = drivers.read_manifest(os.path.join(tmp, "manifest.jsonl"))
            self.assertEqual(len(rows), 2 * 2 * 3)
            self.assertEqual(sum(1 for r in rows if r["class"] == MUST_REJECT), 6)
            self.assertTrue(any(name.endswith("-twin") for name in os.listdir(
                os.path.join(tmp, "r"))))
        with self.assertRaises(SystemExit):
            cli.main(["repro", "--op", "T1", "--seed", "1", "--edition", "0.2", "--twin",
                      "--out", "/nonexistent-hunt-dir"])

    def test_the_docs_describe_the_family(self):
        for rel in ("docs/release-gates.md", "docs/plan/security-hunt-generators.md"):
            with open(os.path.join(REPO, rel), encoding="utf-8") as f:
                text = f.read()
            self.assertTrue("family V" in text, rel)
            self.assertTrue(f"{verified.PINNED_PROGRAMS} programs" in text, rel)


if __name__ == "__main__":
    unittest.main()
