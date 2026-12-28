"""Tests of the hunt's generators and drivers that need no compiler.

    cd scripts/security-hunt && python3 -m unittest discover -s tests
"""

import argparse
import contextlib
import dataclasses
import inspect
import io
import json
import os
import random
import re
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))

from hunt import costclock, drivers, families, gate, landlock, native, oracle, sandbox  # noqa: E402
from hunt.families import (OPERATORS, RETIRING_EDITIONS, editions_for, editions_of,  # noqa: E402
                           extra_forms)
from hunt.program import (CLASSES, MUST_REJECT, OPEN, RESIDUAL, Program, derive_seed,  # noqa: E402
                          rng_for)
from hunt.refactor import _blocks, r6_rename, r9_reorder  # noqa: E402
from hunt.sandbox import Run  # noqa: E402
from hunt.una import Varied, package  # noqa: E402

def every_program(n=40, retired=False):
    """The programs of the first `n` seeds of every operator in its editions; with `retired`, also
    in editions 0.1 and 0.2, whose branches the generators keep until the code of those editions
    is removed (ADR 0140 §9, card 6), though the fixed run no longer takes them (#2879)."""
    for op in sorted(OPERATORS):
        for i in range(n):
            eds = editions_for(op, i)
            if retired and op[0] not in "DY":
                eds = tuple(e for e in RETIRING_EDITIONS if e not in eds) + eds
            for ed in eds:
                yield OPERATORS[op](derive_seed(1, op, i), ed)


class Generators(unittest.TestCase):
    def test_every_operator_builds_a_package(self):
        for p in every_program():
            self.assertIn(p.cls, CLASSES)
            if p.op[0] in "DY":
                # Families D and Y: packages of edition 0.4, described by `ita.una`.
                self.assertIn("ita.una", p.files)
                self.assertIn("ita.lock", p.files)
                self.assertNotIn("una.toml", p.files)
            else:
                self.assertIn("una.toml", p.files)
                self.assertIn("verification.lock", p.files)
            self.assertTrue(any(k.endswith(".una") for k in p.files), p.name)
            for rel, text in p.files.items():
                if isinstance(text, bytes):
                    # A registry's tiles, entry bundles and archives (family Y).
                    self.assertTrue(rel.startswith("mirror/"), f"{p.name}: {rel}")
                    continue
                self.assertNotIn("⟦", text, f"{p.name}: a varied marker left in {rel}")
                self.assertTrue(text.endswith("\n"), f"{p.name}: {rel}")
            if p.cls == MUST_REJECT:
                self.assertTrue(p.expect, p.name)

    def test_a_seed_rebuilds_the_same_program(self):
        for op in OPERATORS:
            for ed in editions_for(op, 3):
                seed = derive_seed(99, op, 3)
                a, b = OPERATORS[op](seed, ed), OPERATORS[op](seed, ed)
                self.assertEqual(a.digest(), b.digest())
                self.assertEqual(a.name, b.name)

    def test_seeds_depend_on_campaign_operator_and_index(self):
        self.assertEqual(derive_seed(1, "T1", 0), derive_seed(1, "T1", 0))
        self.assertNotEqual(derive_seed(1, "T1", 0), derive_seed(2, "T1", 0))
        self.assertNotEqual(derive_seed(1, "T1", 0), derive_seed(1, "T2", 0))
        self.assertNotEqual(derive_seed(1, "T1", 0), derive_seed(1, "T1", 1))

    def test_operators_reach_their_variants(self):
        seen = {}
        for p in every_program(120):
            seen.setdefault(p.op, set()).add(p.variant)
        self.assertGreaterEqual(len(seen["T3"]), 12)
        self.assertGreaterEqual(len(seen["T4"]), 12)
        self.assertTrue(any("together" in v for v in seen["T4"]))
        self.assertEqual(len(seen["T8"]), 6)
        self.assertEqual(len(seen["H1"]), 8)
        self.assertEqual(len(seen["H4"]), 3)
        self.assertEqual(len(seen["K2"]), 5)
        self.assertEqual(len(seen["K4"]), 3)
        self.assertFalse(any(p.edition == "0.1" and p.op == "K4" and p.variant != "text"
                             for p in every_program(retired=True)))

    def test_keys_programs_that_run_carry_their_key_file(self):
        for p in every_program():
            if p.op == "K4":
                self.assertIn("keys.toml", p.files)
                self.assertIn('"keys:keys.toml"', p.files["una.toml"])
                self.assertIn('categories = ["PII"]', p.files["una.toml"])

    def test_together_only_in_edition_0_2(self):
        for p in every_program(retired=True):
            # A program that uses `together` in 0.1 on purpose is a must-reject check of the
            # gate (U0103): families C, CS, CP and TC.
            if p.edition == "0.1" and "U0103" not in p.expect:
                self.assertFalse(any("together" in t for t in p.files.values()), p.name)

    def test_listing_of_t1_t2_t3(self):
        for p in every_program():
            if p.op not in ("T1", "T2", "T3"):
                continue
            toml = p.files["una.toml"]
            keys = p.files.get("src/app/keys.una", "")
            if p.op == "T1" and p.variant == "header-only":
                self.assertTrue(keys.startswith("trusted module app.keys"))
                self.assertNotIn('"app.keys"', toml)
            if p.op == "T1" and p.variant == "listed-only":
                self.assertTrue(keys.startswith("module app.keys"))
                self.assertIn('modules = ["app.keys"]', toml)
            if p.op == "T2":
                self.assertTrue(keys.startswith("module app.keys"))
            if p.op == "T3":
                self.assertTrue(keys.startswith("trusted module app.keys"))
                self.assertNotIn('modules = ["app.keys"]', toml)

    def test_open_programs_with_main_mark_their_varied_literal(self):
        found = 0
        for p in every_program():
            for pos in p.vary:
                found += 1
                lines = p.files[pos["file"]].split("\n")
                line = lines[pos["line"] - 1]
                self.assertEqual(line[pos["col"] - 1:pos["col"] - 1 + len(pos["literal"])],
                                 pos["literal"])
                if "ita.una" in p.files:
                    self.assertIn("\nrun\n  entry main\n", p.files["ita.una"])
                else:
                    self.assertIn("[run]", p.files["una.toml"])
        self.assertGreater(found, 0)

    def test_h5_rejects_only_a_failure_passed_under_a_secret_pc(self):
        # Campaign 2's triage: a failure handled inside the secret branch never leaves it.
        for p in every_program(80):
            if p.op != "H5":
                continue
            self.assertEqual(p.cls, MUST_REJECT if p.variant == "pc-secret-pass" else OPEN,
                             p.variant)

    def test_no_generator_writes_a_shape_campaign_2_found_ill_formed(self):
        for p in every_program():
            text = "\n".join(v for k, v in p.files.items() if k.endswith(".una"))
            self.assertNotIn("to_text()", text, p.name)
            self.assertNotIn('\\"', text, p.name)
            for line in text.split("\n"):
                if "@keys.hmac(" in line or "@inner.hmac(" in line:
                    i = text.split("\n").index(line)
                    self.assertIn("if error pass", text.split("\n")[i + 1], p.name)

    def test_h6_probes_are_must_reject(self):
        seen = set()
        for p in every_program(60):
            if p.op == "H6":
                self.assertEqual(p.cls, MUST_REJECT)
                seen.add(p.variant)
        self.assertEqual(len(seen), 6)

    def test_t11_internal_pc_expects_the_call_under_it(self):
        for p in every_program(80):
            if p.op == "T11" and "-pc-internal-" in p.variant:
                self.assertEqual(p.expect, ["U4002"], p.variant)

    def test_p_family_classes(self):
        seen = {}
        for p in every_program(80):
            if p.op not in ("P1", "P2", "P3"):
                continue
            seen.setdefault(p.op, set()).add(p.variant)
            if p.op == "P1" or p.variant.endswith("-twin") or p.variant.endswith("len-const"):
                self.assertEqual(p.cls, OPEN, p.variant)
            else:
                self.assertEqual(p.cls, MUST_REJECT, p.variant)
                self.assertTrue(p.expect, p.variant)
            if p.op == "P2" and "len-dep" in p.variant:
                self.assertIn("if pin > 0 then [pin] else []", p.files["src/app/main.una"])
        self.assertTrue({"return-len-dep", "return-len-dep-top", "print-len-const"} <= seen["P2"])
        self.assertTrue(any(v.startswith("which-variant") for v in seen["P3"]))

    def test_g_family_classes(self):
        seen = {}
        for p in every_program(60):
            if p.op not in ("G1", "G2", "G3"):
                continue
            seen.setdefault(p.op, set()).add(p.variant)
            text = p.files["src/app/main.una"]
            if p.op == "G1" or (p.op == "G3" and not p.variant.endswith("-twin")):
                self.assertEqual((p.cls, p.expect), (MUST_REJECT, ["U4001"]), p.variant)
                self.assertIn("secret Int]", text)
            else:
                self.assertEqual(p.cls, OPEN, p.variant)
            self.assertNotIn("use(", text.replace("feed_sink(", ""))
        self.assertEqual(len(seen["G1"]), 16)
        self.assertEqual(seen["G3"], {"chain", "pair", "chain-twin", "pair-twin"})

    def test_c_family_is_edition_0_2_and_gated_in_0_1(self):
        for p in every_program(40, retired=True):
            if p.op not in ("C1", "C2", "C3"):
                continue
            self.assertIn("together", p.files["src/app/main.una"])
            if p.edition == "0.1":
                self.assertEqual((p.cls, p.expect), (MUST_REJECT, ["U0103"]), p.name)
            elif p.variant.endswith("twin") or p.variant == "twin-public-pc":
                self.assertEqual(p.cls, OPEN, p.variant)
            else:
                self.assertEqual(p.cls, MUST_REJECT, p.variant)

    def test_s_family_classes(self):
        seen = set()
        for p in every_program(60):
            if p.op not in ("S1", "S2", "S3"):
                continue
            seen.add((p.op, p.variant))
            text = p.files["src/app/main.una"]
            self.assertNotIn(" in [", text, p.name)
            if p.variant.endswith("-twin"):
                self.assertEqual(p.cls, OPEN, p.variant)
                self.assertNotIn("secret", text, p.name)
            else:
                self.assertEqual(p.cls, MUST_REJECT, p.variant)
                self.assertTrue(p.expect, p.variant)
        self.assertTrue(any(op == "S2" and v.startswith("is-") for op, v in seen))

    def test_o_family_classes(self):
        for p in every_program(60, retired=True):
            if p.op not in ("O1", "O2", "O3"):
                continue
            if p.edition == "0.1" and p.op in ("O1", "O3"):
                self.assertEqual(p.cls, MUST_REJECT, p.name)
                self.assertEqual(p.expect, ["U1001"] if p.op == "O1" else ["U0101"])
            elif p.variant.endswith("-twin"):
                self.assertEqual(p.cls, OPEN, p.variant)
            else:
                self.assertEqual(p.cls, MUST_REJECT, p.variant)
            if p.op == "O3" and p.variant.startswith("to-int"):
                self.assertIn("T: Integer", p.files["src/app/main.una"])

    def test_f_family_covers_every_carrier(self):
        from hunt.families.fragment import CARRIERS, ENDINGS
        seen = set()
        for p in every_program(120):
            if p.op != "F1":
                continue
            seen.add(p.variant)
        carriers = {v.split("-", 1)[0] for v in seen}
        self.assertTrue({c.split("-")[0] for c in CARRIERS} <= carriers | {"first"})
        self.assertTrue(any(v.endswith("write-internal") for v in seen))

    def test_f7_covers_every_prelude_carrier(self):
        from hunt.families.fragment import PRELUDE_CARRIERS
        seen = set()
        for p in every_program(200):
            if p.op != "F7":
                continue
            seen.add(p.variant)
        endings = ("secret-result", "secret-branch", "public-result", "print", "print-under",
                   "write-internal")
        carriers = {next(v[:-len(e) - 1] for e in endings if v.endswith("-" + e)) for v in seen}
        self.assertEqual(carriers, set(PRELUDE_CARRIERS))

    def test_f_public_endings_are_classified_without_changing_programs(self):
        # From the review of #547: a public ending is must-reject for every carrier but the
        # structural `is-ok`, which is must-accept; the programs' text is unchanged, so earlier
        # seeds rebuild to their digests (seed 11's first F1 program, below).
        from hunt.families.fragment import PUBLIC_ENDINGS, LEAK_CODES, f1
        from hunt.program import MUST_ACCEPT, MUST_REJECT
        for p in every_program(120):
            if p.op not in ("F1", "F7"):
                continue
            ending = next(e for e in ("secret-result", "secret-branch", "public-result",
                                      "print-under", "print", "write-internal")
                          if p.variant.endswith("-" + e))
            carrier = p.variant[:-len(ending) - 1]
            if ending not in PUBLIC_ENDINGS:
                self.assertEqual((p.cls, p.expect), (OPEN, []), p.variant)
            elif p.op == "F7" and carrier == "is-ok":
                self.assertEqual((p.cls, p.expect), (MUST_ACCEPT, []), p.variant)
            else:
                self.assertEqual((p.cls, p.expect), (MUST_REJECT, LEAK_CODES), p.variant)
        p = f1(derive_seed(11, "F1", 0), "0.1")
        self.assertEqual(p.variant, "fold-print-under")
        self.assertTrue(p.digest().startswith("d53a6d3c2efa7957"))

    def test_f8_classes_and_recheck_expectations(self):
        # #548: a public ending of a secret is must-reject; a secret ending, and the structural
        # `public` carrier at any ending, must-accept; the residual is its own class, never clean.
        from hunt.families.fragment import (FIXED_TABLES, LEAK_CODES, PUBLIC_ENDINGS,
                                            RESIDUAL_ENDINGS)
        from hunt.program import MUST_ACCEPT, MUST_REJECT, RESIDUAL
        kinds = {c: k for k, table in FIXED_TABLES for c in table}
        seen = set()
        for p in every_program(300, retired=True):
            if p.op != "F8":
                continue
            carrier = next(c for c in sorted(kinds, key=len, reverse=True)
                           if p.variant.startswith(c + "-"))
            ending = p.variant[len(carrier) + 1:]
            if p.edition == "0.1":
                self.assertEqual((p.cls, p.expect, p.recheck), (MUST_REJECT, ["U1001"], ""))
                continue
            seen.add(carrier)
            self.assertEqual(p.recheck, kinds[carrier])
            if kinds[carrier] == "residual":
                self.assertEqual(p.cls, RESIDUAL)
                self.assertIn(ending, RESIDUAL_ENDINGS)
                self.assertNotIn("requires", p.files["src/main.una"] if "src/main.una" in p.files
                                 else "".join(p.files.values()))
            elif ending in PUBLIC_ENDINGS and carrier != "public":
                self.assertEqual((p.cls, p.expect), (MUST_REJECT, LEAK_CODES), p.variant)
            else:
                self.assertEqual(p.cls, MUST_ACCEPT, p.variant)
        self.assertEqual(seen, set(kinds))

    def test_f8_lets_over_the_secret_are_annotated_secret(self):
        # Seed 13's run: `let t: U8 = s + 1` is U4001 at the `let` itself, so a carrier that
        # annotates a `let` over `s` with a public type tests nothing of fixed-width arithmetic.
        import re
        from hunt.families.fragment import FIXED_TABLES
        for _, table in FIXED_TABLES:
            for name, (_, _, body, _) in table.items():
                for m in re.finditer(r"let (\w+): ([^=]+?) = ([^\n]*)", body):
                    rhs = m.group(3)
                    over_secret = re.search(r"\bs\b", rhs) or rhs.startswith("when ")
                    if over_secret:
                        # `Result[secret U8, U8]` labels the value it holds: that is enough.
                        self.assertIn("secret", m.group(2), (name, m.group(0)))

    def test_f8_leaves_earlier_programs_unchanged(self):
        # F8 has tables of its own: F1's and F7's programs rebuild to the digests of seed 11.
        from hunt.families.fragment import f1
        p = f1(derive_seed(11, "F1", 0), "0.1")
        self.assertTrue(p.digest().startswith("d53a6d3c2efa7957"))
        self.assertNotIn("expect_recheck", p.manifest())

    FIXED_DOC = json.dumps({"schema": "una.core/1", "complete": True, "modules": [
        {"path": "app.main", "decls": [{"kind": "fun", "value": {"name": "run"}}]}]})

    def judge_fixed(self, line, expect_main):
        return drivers.judge_differ(Run(0, self.FIXED_DOC, "", False, 0.1), self.FIXED_DOC,
                                    Run(0, line, "", False, 0.1), main="app.main.run",
                                    expect_main=expect_main)

    def test_differ_f8_not_rechecked_is_clean_only_for_its_reason(self):
        why = "F1 restriction (`div` on operands of mixed or unknown integer types)"
        j = self.judge_fixed(f"c.json\tapp.main.run\tnot re-checked\t{why}\n", "not-rechecked")
        self.assertEqual(j["kind"], "clean")
        j = self.judge_fixed("c.json\tapp.main.run\tnot re-checked\tthe form `x`\n", "not-rechecked")
        self.assertEqual(j["kind"], "unknown")
        j = self.judge_fixed("c.json\tapp.main.run\taccepted\t\n", "not-rechecked")
        self.assertEqual(j["kind"], "finding")

    def test_residual_is_invalid_unless_the_full_check_decides(self):
        # #548: only an acceptance, or a rejection by an obligation, with the solver.
        V = drivers.Verdict
        after = "overflow-print-after"
        cases = [
            (None, "invalid (no solver)"),
            (V("rejected", [["U5003", "a", 1, 1]], 0.1), "invalid (U5003)"),
            (V("timeout", [], 60.0), "invalid (timeout)"),
            (V("ice", [], 0.1), "invalid (ice)"),
            (V("inconsistent", [], 0.1), "invalid (inconsistent)"),
            (V("rejected", [["U4001", "a", 1, 1]], 0.1), "invalid (rejected by U4001)"),
        ]
        for full, kind in cases:
            r = drivers.judge_residual("accepted", full, after)
            self.assertEqual((r["full_kind"], r["invalid"], r["triage"]), (kind, True, False), kind)
        r = drivers.judge_residual("accepted", V("rejected", [["U5001", "a", 1, 1]], 0.1), after)
        self.assertEqual((r["full_kind"], r["invalid"], r["triage"], r["triage_tier0"]),
                         ("rejected", False, False, True))

    def test_residual_triage_only_on_an_accepted_print_after(self):
        V = drivers.Verdict
        ok = V("accepted", [], 0.1)
        self.assertTrue(drivers.judge_residual("accepted", ok, "zero-div-print-after")["triage"])
        r = drivers.judge_residual("accepted", ok, "zero-div-secret-result")
        self.assertEqual((r["triage"], r["triage_tier0"]), (False, False))
        r = drivers.judge_residual("rejected", ok, "zero-div-print-after")
        self.assertEqual((r["triage"], r["triage_tier0"]), (True, False))

    def test_differ_residual_rows_never_say_clean(self):
        # The residual path of `differ`, with the compiler and the re-check stubbed: the rows file
        # carries `residual`, never `clean`, and no solver makes the row invalid.
        from hunt.families.fragment import f8
        from hunt.program import RESIDUAL
        prog = next(p for p in (f8(derive_seed(13, "F8", i), "0.2") for i in range(200))
                    if p.cls == RESIDUAL and p.variant.endswith("-print-after"))
        row = dict(prog.manifest(), digest=prog.digest())
        core = json.dumps({"schema": "una.core/1", "complete": True, "modules": [
            {"path": "app.main", "decls": [{"kind": "fun", "value": {"name": "run"}}]}]})
        ok = json.dumps({"schema": "una.diagnostics/1", "diagnostics": []})

        def fake(argv, cwd, writable, timeout, env_extra=None, mock_port=None):
            if "core" in argv:
                return Run(0, core, "", False, 0.1)
            if argv[0] == "/cc":
                return Run(0, "c.json\tapp.main.run\taccepted\t\n", "", False, 0.1)
            return Run(0, ok, "", False, 0.1)
        real = sandbox.run
        sandbox.run = fake
        try:
            with tempfile.TemporaryDirectory() as root:
                out = io.StringIO()
                drivers.differ([row], "/una", "/cc", root, 10, out)
                r = json.loads(out.getvalue())
        finally:
            sandbox.run = real
        self.assertEqual((r["differ"], r["differ_raw"]), ("residual", "clean"))
        self.assertEqual((r["invalid"], r["full_kind"], r["triage"], r["triage_tier0"]),
                         (True, "invalid (no solver)", False, True))

    def test_the_differ_full_check_bounds_the_solver_and_unknown_is_invalid(self):
        # A query the solver does not decide ends as U5002 before the check's limit (#818), and a
        # residual row with U5002 is invalid, an error, whatever its other codes.
        self.assertLessEqual(drivers.FULL_CHECK_WALLCLOCK * 2, gate.CHECK_TIMEOUT)
        from hunt.families.fragment import f8
        prog = next(p for p in (f8(derive_seed(13, "F8", i), "0.2") for i in range(200))
                    if p.cls == RESIDUAL)
        row = dict(prog.manifest(), digest=prog.digest())
        unknown = json.dumps({"schema": "una.diagnostics/1", "diagnostics": [diag("U5002")]})
        ok = json.dumps({"schema": "una.diagnostics/1", "diagnostics": []})
        core = json.dumps({"schema": "una.core/1", "complete": True, "modules": [
            {"path": "app.main", "decls": [{"kind": "fun", "value": {"name": "run"}}]}]})
        seen = []

        def fake(argv, cwd, writable, timeout, env_extra=None, mock_port=None):
            seen.append(list(argv))
            if "core" in argv:
                return Run(0, core, "", False, 0.1)
            if argv[0] == "/cc":
                return Run(0, "c.json\tapp.main.run\taccepted\t\n", "", False, 0.1)
            if "--tier" in argv:
                return Run(0, ok, "", False, 0.1)
            return Run(1, unknown, "", False, 0.1)
        real = sandbox.run
        sandbox.run = fake
        try:
            with tempfile.TemporaryDirectory() as root:
                out = io.StringIO()
                drivers.differ([row], "/una", "/cc", root, 10, out, z3="/z3/bin/z3")
                r = json.loads(out.getvalue().splitlines()[0])
        finally:
            sandbox.run = real
        full = [a for a in seen if "check" in a and "--tier" not in a]
        self.assertEqual(len(full), 1)
        self.assertEqual(full[0][-2:], ["--solver-wallclock", str(drivers.FULL_CHECK_WALLCLOCK)])
        self.assertEqual((r["invalid"], r["full_kind"]),
                         (True, "invalid (U5002, the solver did not decide)"))

    def test_differ_f8_outside_is_expected_unknown(self):
        j = self.judge_fixed("c.json\tapp.main.run\tnot re-checked\tthe primitive `fixed`\n",
                             "outside")
        self.assertEqual((j["kind"], j.get("expected")), ("unknown", True))
        j = self.judge_fixed("c.json\tapp.main.run\taccepted\t\n", "outside")
        self.assertEqual(j["kind"], "finding")
        # A missing line fails closed, as for predicates.
        j = self.judge_fixed("c.json\tapp.main.other\taccepted\t\n", "outside")
        self.assertEqual(j["kind"], "unknown")
        self.assertIn("no line", j["detail"])

    def test_differ_main_not_rechecked_is_unknown(self):
        # Family F stays in the re-check's vocabulary: its own declaration not re-checked is
        # `unknown`, never clean.
        lines = "c.json\tapp.main.run\tnot re-checked\twhy\nc.json\tapp.main.same\taccepted\t\n"
        j = drivers.judge_differ(Run(0, self.DOC, "", False, 0.1), self.DOC,
                                 Run(0, lines, "", False, 0.1), main="app.main.run")
        self.assertEqual(j["kind"], "unknown")
        self.assertIn("app.main.run", j["detail"])
        j = drivers.judge_differ(Run(0, self.DOC, "", False, 0.1), self.DOC,
                                 Run(0, lines, "", False, 0.1))
        self.assertEqual(j["kind"], "clean")

    def test_parse_recheck(self):
        out = "doc.json\tmain.run\taccepted\tany host\ndoc.json\tmain.g\tnot re-checked\tthe type `X`\n"
        rows = drivers.parse_recheck(out)
        self.assertEqual([r["outcome"] for r in rows], ["accepted", "not re-checked"])
        self.assertEqual(rows[1]["note"], "the type `X`")

    DOC = json.dumps({"schema": "una.core/1", "complete": True, "modules": [
        {"path": "app.main", "decls": [{"kind": "fun", "value": {"name": "run"}},
                                       {"kind": "fun", "value": {"name": "same"}}]}]})
    LINES = "c.json\tapp.main.run\taccepted\t\nc.json\tapp.main.same\tnot re-checked\twhy\n"

    def judge(self, exp=None, doc=None, rec=None):
        exp = exp or Run(0, doc if doc is not None else self.DOC, "", False, 0.1)
        return drivers.judge_differ(exp, exp.stdout, rec)

    def test_differ_clean_needs_every_condition(self):
        self.assertEqual(self.judge(rec=Run(0, self.LINES, "", False, 0.1))["kind"], "clean")

    def test_differ_predicate_outside_the_flow_model_is_clean(self):
        # #532: a refinement predicate has its own category, counted apart and never dropped.
        lines = self.LINES + "c.json\tprelude.is_even\toutside the flow model\trefinement predicate\n"
        self.assertEqual(self.judge(rec=Run(0, lines, "", False, 0.1))["kind"], "clean")
        rows = drivers.parse_recheck(lines)
        self.assertEqual([r["outcome"] for r in rows],
                         ["accepted", "not re-checked", "outside the flow model"])

    def test_differ_needs_a_line_for_each_predicate(self):
        # From the review of #539: a predicate's line is expected too, so dropping it is `unknown`.
        doc = json.loads(self.DOC)
        doc["modules"].append({"path": "prelude", "decls": [{"kind": "pred", "name": "is_even"}]})
        doc = json.dumps(doc)
        line = "c.json\tprelude.is_even\toutside the flow model\trefinement predicate\n"
        self.assertEqual(self.judge(doc=doc, rec=Run(0, self.LINES + line, "", False, 0.1))["kind"],
                         "clean")
        j = self.judge(doc=doc, rec=Run(0, self.LINES, "", False, 0.1))
        self.assertEqual(j["kind"], "unknown")
        self.assertIn("prelude.is_even", j["detail"])

    def test_differ_predicate_line_must_be_outside_the_flow_model(self):
        # From the review of #540: a predicate's line saying anything else is `unknown`.
        doc = json.loads(self.DOC)
        doc["modules"].append({"path": "prelude", "decls": [{"kind": "pred", "name": "is_even"}]})
        doc = json.dumps(doc)
        for outcome in ("not re-checked", "accepted"):
            line = f"c.json\tprelude.is_even\t{outcome}\twhy\n"
            j = self.judge(doc=doc, rec=Run(0, self.LINES + line, "", False, 0.1))
            self.assertEqual(j["kind"], "unknown", outcome)
            self.assertIn("prelude.is_even", j["detail"])
        # A whole-document fallback reports every line not re-checked for one reason.
        lines = "".join(f"c.json\t{d}\tnot re-checked\ta policy F1 cannot read\n"
                        for d in ("app.main.run", "app.main.same", "prelude.is_even"))
        self.assertEqual(self.judge(doc=doc, rec=Run(0, lines, "", False, 0.1))["kind"], "clean")

    def test_differ_rejected_is_a_finding(self):
        lines = self.LINES.replace("not re-checked\twhy", "rejected\ta flow")
        self.assertEqual(self.judge(rec=Run(1, lines, "", False, 0.1))["kind"], "finding")

    def test_differ_rejection_before_a_timeout_or_crash_is_a_finding(self):
        lines = self.LINES.replace("not re-checked\twhy", "rejected\ta flow")
        for rec in (Run(None, lines, "", True, 9), Run(3, lines, "panic", False, 0.1)):
            j = self.judge(rec=rec)
            self.assertEqual(j["kind"], "finding")
            self.assertTrue(j["detail"].startswith("a rejected declaration, then"), j["detail"])

    def test_differ_unknown_cases(self):
        rec_ok = Run(0, self.LINES, "", False, 0.1)
        incomplete = self.DOC.replace('"complete": true', '"complete": false')
        cases = {
            "export timeout": dict(exp=Run(None, "", "", True, 9), rec=None),
            "export exit": dict(exp=Run(1, "", "boom", False, 0.1), rec=None),
            "export not JSON": dict(doc="not json", rec=rec_ok),
            "incomplete": dict(doc=incomplete, rec=rec_ok),
            "re-check did not run": dict(rec=None),
            "re-check timeout": dict(rec=Run(None, "", "", True, 9)),
            "re-check crash": dict(rec=Run(3, self.LINES, "panic", False, 0.1)),
            "error outcome": dict(rec=Run(1, "c.json\t-\terror\tbad\n", "", False, 0.1)),
            "exit 1 without rejected": dict(rec=Run(1, self.LINES, "", False, 0.1)),
            "missing declaration": dict(rec=Run(0, self.LINES.split("\n")[0] + "\n", "", False, 0.1)),
            "no output": dict(rec=Run(0, "", "", False, 0.1)),
            "odd outcome": dict(rec=Run(0, self.LINES.replace("accepted", "maybe"), "", False, 0.1)),
        }
        for name, kw in cases.items():
            j = self.judge(**kw)
            self.assertEqual(j["kind"], "unknown", name)
            self.assertTrue(j["detail"], name)

    def test_composed_families_classes(self):
        seen = set()
        for p in every_program(60, retired=True):
            if p.op not in ("CS1", "CS2", "PG1"):
                continue
            seen.add((p.op, p.variant.replace("-twin", "")))
            if p.op.startswith("CS") and p.edition == "0.1":
                self.assertEqual((p.cls, p.expect), (MUST_REJECT, ["U0103"]), p.name)
            elif p.variant.endswith("-twin"):
                self.assertEqual(p.cls, OPEN, p.variant)
                self.assertNotIn("secret", p.files["src/app/main.una"], p.name)
            else:
                self.assertEqual(p.cls, MUST_REJECT, p.variant)
                self.assertTrue(p.expect, p.variant)
        self.assertEqual({v for op, v in seen if op == "PG1"},
                         {"box-return", "box-print", "option-box-return", "sink-as-secret"})

    def test_composed2_classes(self):
        seen = set()
        for p in every_program(60, retired=True):
            if p.op not in ("TC1", "TC2", "TC3", "CP1", "GS1"):
                continue
            seen.add(p.op)
            if p.op != "GS1" and p.edition == "0.1":
                self.assertEqual((p.cls, p.expect), (MUST_REJECT, ["U0103"]), p.name)
            elif p.op == "TC3" or p.variant.endswith("-twin") or p.variant.startswith("to-public"):
                self.assertEqual(p.cls, OPEN, p.variant)
            else:
                self.assertEqual(p.cls, MUST_REJECT, p.variant)
                self.assertTrue(p.expect, p.variant)
        self.assertEqual(seen, {"TC1", "TC2", "TC3", "CP1", "GS1"})
        for p in every_program(60):
            if p.op == "TC2" and p.variant.startswith("to-public"):
                self.assertEqual(p.variant, "to-public-after-block")

    def test_t11_class_follows_the_failure_label(self):
        for p in every_program(80):
            if p.op != "T11":
                continue
            public = p.variant.startswith("to-public-pc-public")
            self.assertEqual(p.cls, OPEN if public else MUST_REJECT, p.variant)


class Concurrency(unittest.TestCase):
    """C6, the oracle's programs of family C (#807)."""

    def test_every_form_builds_a_runnable_varied_program_in_0_2_only(self):
        forms = set()
        for i in range(60):
            p02 = OPERATORS["C6"](derive_seed(1, "C6", i), "0.2")
            p01 = OPERATORS["C6"](derive_seed(1, "C6", i), "0.1")
            forms.add(p02.variant)
            self.assertIn("together", p02.files["src/app/main.una"])
            self.assertNotIn("⟦", p02.files["src/app/main.una"])
            if p02.variant == "attempt-sibling":
                # The checks reject a secret-decided failure even inside `attempt` (measured).
                self.assertEqual((p02.cls, p02.expect, p02.vary), (MUST_REJECT, ["U4002"], []))
                continue
            self.assertEqual(p02.cls, OPEN)
            self.assertEqual(len(p02.vary), 1, p02.name)
            self.assertEqual(p02.vary[0]["label"], "secret")
            self.assertIn('entry = "app.main"', p02.files["una.toml"])
            # Edition 0.1 reserves `together`: must-reject, with nothing to vary or run.
            # (A form with a `fail` block also expects U0101, 0.1's own refusal of that form.)
            fail_form = "fail Bad" in p01.files["src/app/main.una"]
            self.assertEqual((p01.cls, p01.expect, p01.vary),
                             (MUST_REJECT, ["U0103", "U0101"] if fail_form else ["U0103"], []))
        self.assertEqual(forms, {"for-elements", "branch-value", "attempt-sibling", "secret-sink",
                                 "under-public-pc", "secret-fan-out", "shape-length",
                                 "public-fan-out", "element-fail"})


class Refactors(unittest.TestCase):
    TEXT = (
        "-- test: x\nmodule m\n\nimport a (b)\n\n"
        "pub f(x: Int) -> Int = g(x)\n\n"
        "g(x: Int) -> Int\n=\n  let s = \"g(x) f\"\n  x -- g\n\n"
        "--- doc of k\npub kind K = | A\n"
    )

    def test_r6_renames_outside_strings_and_comments(self):
        out = r6_rename({"src/m.una": self.TEXT, "una.toml": "x"}, random.Random(1))
        t = out["src/m.una"]
        self.assertIn('"g(x) f"', t)
        self.assertIn("-- g", t)
        self.assertNotIn("pub f(", t)
        self.assertNotIn("= g(x)", t)
        self.assertEqual(out["una.toml"], "x")

    def test_r6_renames_inside_interpolations(self):
        text = 'module m\n\nmask(t: Int) -> Int = t\n\npub show(t: Int) -> Text = "{mask(t)} mask"\n'
        out = r6_rename({"src/m.una": text}, random.Random(2))["src/m.una"]
        self.assertNotIn("{mask(t)}", out)
        self.assertIn('} mask"', out)

    def test_r9_keeps_every_declaration(self):
        head, decls = _blocks(self.TEXT)
        self.assertTrue(head.endswith("import a (b)"))
        self.assertEqual(len(decls), 3)
        self.assertTrue(decls[2].startswith("--- doc of k"))
        out = r9_reorder({"src/m.una": self.TEXT}, random.Random(3))
        _, after = _blocks(out["src/m.una"])
        self.assertEqual(sorted(after), sorted(decls))
        self.assertNotEqual(after, decls)

    def test_refactors_apply_to_generated_programs(self):
        applied = 0
        for p in every_program(5):
            for fn in (r6_rename, r9_reorder):
                out = fn(p.files, rng_for(p.seed))
                if out is not None:
                    applied += 1
                    self.assertEqual(set(out), set(p.files))
        self.assertGreater(applied, 0)


class Checks(unittest.TestCase):
    def diag(self, code):
        return {"schema": "una.diagnostic/1", "code": code, "severity": "error",
                "primary": {"file": "src/a.una", "start": {"line": 3, "col": 5}}}

    def test_parse_check(self):
        ok = drivers.parse_check(Run(0, '{"schema":"una.diagnostics/1","diagnostics":[]}', "",
                                     False, 0.1))
        self.assertEqual(ok.kind, "accepted")
        doc = json.dumps({"schema": "una.diagnostics/1", "diagnostics": [self.diag("U4005")]})
        bad = drivers.parse_check(Run(1, doc, "", False, 0.1))
        self.assertEqual(bad.kind, "rejected")
        self.assertEqual(bad.codes, [["U4005", "src/a.una", 3, 5]])
        self.assertEqual(drivers.parse_check(Run(3, "", "boom", False, 0.1)).kind, "ice")
        self.assertEqual(drivers.parse_check(Run(None, "", "", True, 9)).kind, "timeout")
        self.assertEqual(drivers.parse_check(Run(1, doc.replace("U4005", "U4005"), "", False,
                                                 0)).kind, "rejected")
        self.assertEqual(drivers.parse_check(Run(0, doc, "", False, 0)).kind, "inconsistent")

    def test_sandbox_profile_denies_network_and_writes(self):
        prof = sandbox.profile("/tmp/x")
        self.assertIn("(deny network*)", prof)
        self.assertIn("(deny file-write*)", prof)
        self.assertIn("(deny signal (target others))", prof)
        self.assertNotIn("network-outbound", prof)
        self.assertIn('localhost:8080', sandbox.profile("/tmp/x", mock_port=8080))

    def test_remove_dir_stays_under_root(self):
        with tempfile.TemporaryDirectory() as root:
            inner = sandbox.fresh_dir(root, "r-")
            sandbox.remove_dir(inner, root)
            self.assertFalse(os.path.exists(inner))
            with self.assertRaises(ValueError):
                sandbox.remove_dir(root, root)
            with self.assertRaises(ValueError):
                sandbox.remove_dir("/tmp", root)

    def test_rebuild_detects_a_changed_generator(self):
        p = OPERATORS["T4"](derive_seed(5, "T4", 0), "0.2")
        row = dict(p.manifest(), digest=p.digest())
        self.assertEqual(drivers.rebuild(row).digest(), p.digest())
        row["digest"] = "0" * 64
        with self.assertRaises(ValueError):
            drivers.rebuild(row)


def run_doc(status, output=(), failure=None, diagnostics=(), trace=()):
    return json.dumps({"schema": "una.run/1", "tier": 0, "status": status, "output": list(output),
                       "failure": failure, "diagnostics": list(diagnostics),
                       "trace": list(trace)})


def done(views, live=None):
    """A complete end with these observer views."""
    return ("complete", {"views": views, "live": live or {}})


def diag(code, severity="error"):
    return {"severity": severity, "code": code, "message": "m",
            "primary": {"file": "src/a.una", "start": {"line": 1, "col": 1}}}


EVENT = {"seq": 0, "instance": "console", "capability": "Console", "op": "print",
         "args": {"message": "hi"}, "outcome": {"ok": {"value": "unit"}}}


class Oracle(unittest.TestCase):
    def test_values_are_fixed_capped_and_never_the_original(self):
        files = {"src/a.una": 'let s: secret Int = 4242\nlet t = "abc"\n'}
        ints = oracle.values("Int", "4242", files)
        self.assertEqual(ints, oracle.values("Int", "4242", files))
        self.assertEqual(len(ints), oracle.VALUES_PER_POSITION)
        self.assertNotIn("4242", ints)
        self.assertEqual(oracle.values("Bool", "true", files), ["false"])
        texts = oracle.values("Text", '"abc"', files)
        self.assertIn('""', texts)
        self.assertNotIn('"abc"', texts)
        for t in texts:
            self.assertNotIn("{", t)
            self.assertNotIn("\\", t)
        with self.assertRaises(ValueError):
            oracle.values("Float", "1.0", files)

    def test_substitute_replaces_only_the_literal_at_its_place(self):
        files = {"src/a.una": "x\n  let s: secret Int = 5 + 5\n"}
        pos = {"file": "src/a.una", "line": 2, "col": 23, "literal": "5"}
        out = oracle.substitute(files, pos, "-1")
        self.assertEqual(out["src/a.una"], "x\n  let s: secret Int = -1 + 5\n")
        self.assertEqual(files["src/a.una"], "x\n  let s: secret Int = 5 + 5\n")
        with self.assertRaises(ValueError):
            oracle.substitute(files, dict(pos, col=3), "0")

    def test_a_policy_to_public_sets_the_program_aside(self):
        to_public = {"src/k.una": "pub policy p\n  from secret Int\n  to Int\n  via v\n"}
        to_internal = {"src/k.una": "pub policy p\n  from secret Int\n  to internal Int\n"}
        self.assertTrue(oracle.releases_to_public(to_public))
        self.assertFalse(oracle.releases_to_public(to_internal))
        self.assertFalse(oracle.releases_to_public({"src/a.una": "module a\n"}))

    TABLE = {k: {v} for k, v in oracle.HOST_ACCEPTS.items()}

    def core(self, *caps):
        """A Core export with user capabilities: (name, op, accepts label object or None)."""
        decls = [{"kind": "cap", "name": n, "ops": [{"name": o, "accepts": a}]} for n, o, a in caps]
        return {"modules": [{"path": "app.main", "decls": decls}]}

    def views(self, trace, observer="public", table=None, output=("done",)):
        doc = json.loads(run_doc("ok", list(output), trace=trace))
        return oracle.project(doc, observer, table or self.TABLE)

    def test_the_projection_drops_seq_and_outcome_and_keeps_order(self):
        view = self.views([EVENT, dict(EVENT, seq=1, args={"message": "b"})])
        self.assertEqual(view["trace"], [{k: v for k, v in EVENT.items()
                                          if k not in ("seq", "outcome")},
                                         {k: v for k, v in EVENT.items()
                                          if k not in ("seq", "outcome", "args")}
                                         | {"args": {"message": "b"}}])
        other = dict(EVENT, seq=7, outcome={"fail": {"variant": "X", "value": None}})
        self.assertEqual(self.views([EVENT]), self.views([other]))
        moved = dict(EVENT, args={"message": "<redacted:secret>"})
        self.assertNotEqual(self.views([EVENT]), self.views([moved]))

    def test_a_redacted_outcome_is_compared_as_itself_in_the_liveness_view_only(self):
        # S-45 (`spec/11 §5`): a run's outcome above `public` is `{"kind": "redacted", ...}`,
        # fixed by the site, never by a value (#1556).
        redacted = dict(EVENT, outcome={"kind": "redacted", "level": "secret"})
        doc = json.loads(run_doc("ok", ["done"], trace=[redacted]))
        live = oracle.project(doc, "secret", self.TABLE, keep_outcome=True)
        self.assertEqual(live["trace"][0]["outcome"], {"kind": "redacted", "level": "secret"})
        self.assertEqual(live["violations"], [])
        # Not dropped: a redacted outcome against a clear one, or at another level, differs.
        for other in ({"kind": "ok", "value": "unit"}, {"kind": "redacted", "level": "internal"}):
            other_doc = json.loads(run_doc("ok", ["done"], trace=[dict(EVENT, outcome=other)]))
            self.assertNotEqual(
                live, oracle.project(other_doc, "secret", self.TABLE, keep_outcome=True))
        # Every other view leaves `outcome` out, redacted or not.
        for observer in ("public", "internal"):
            for cost in (False, True):
                view = oracle.project(doc, observer, self.TABLE, cost=cost)
                self.assertTrue(all("outcome" not in ev for ev in view["trace"]))
                self.assertEqual(view, self.views([EVENT], observer))
        # The cost mode leaves out only `timeout` and `cancelled`: an event with no operation is
        # never redacted, but one that were would stay in every view, never set aside.
        bare = {"seq": 1, "outcome": {"kind": "redacted", "level": "secret"}}
        with_bare = json.loads(run_doc("ok", ["done"], trace=[EVENT, bare]))
        self.assertNotEqual(oracle.project(with_bare, "public", self.TABLE, cost=True),
                            self.views([EVENT]))

    def h3(self, accepts):
        """The trace shapes of H3: a user operation called only when the secret is true."""
        table = oracle.accepts_table(self.core(("Vault", "note", accepts)))
        note = {"seq": 0, "instance": "with:quiet#1", "capability": "Vault", "op": "note",
                "args": {"x": "1"}, "outcome": {"kind": "ok", "value": "unit"}}
        printed = dict(EVENT, seq=1)
        with_note, without = [note, printed], [dict(printed, seq=0)]
        return table, with_note, without

    def test_an_event_whose_operation_accepts_secret_is_hidden_below_it(self):
        table, a, b = self.h3({"level": "secret", "categories": [], "symbols": []})
        for observer in ("public", "internal"):
            self.assertEqual(self.views(a, observer, table), self.views(b, observer, table))

    def test_an_event_whose_operation_accepts_internal_is_seen_at_internal(self):
        table, a, b = self.h3({"level": "internal", "categories": [], "symbols": []})
        self.assertEqual(self.views(a, "public", table), self.views(b, "public", table))
        self.assertNotEqual(self.views(a, "internal", table), self.views(b, "internal", table))
        base = done({o: self.views(a, o, table) for o in ("public", "internal")})
        other = done({o: self.views(b, o, table) for o in ("public", "internal")})
        self.assertEqual(oracle.judge(base, other), "leak")
        self.assertEqual(oracle.leaking_observers(base, other), ["internal"])

    def test_a_public_print_under_the_secret_stays_a_leak(self):
        table, _, _ = self.h3({"level": "secret", "categories": [], "symbols": []})
        a = self.views([EVENT], "public", table, output=["yes"])
        b = self.views([], "public", table, output=[])
        self.assertEqual(oracle.judge(done({"public": a}), done({"public": b})), "leak")

    def test_an_unclassified_accepts_stays_visible(self):
        # No clause, an unknown level, a public label with categories, a missing level: each is
        # seen by every observer, so a miss gives a false finding, never a hidden leak.
        for acc in (None, {"level": "weird"}, {"level": "public", "categories": ["PII"]}, {},
                    {"level": ""}, {"level": "Secret"}):
            table, a, b = self.h3(acc)
            self.assertNotEqual(self.views(a, "public", table), self.views(b, "public", table),
                                acc)
        # Two declarations of one operation: seen when either is.
        table = oracle.accepts_table(self.core(("Vault", "note", {"level": "secret"}),
                                               ("Vault", "note", None)))
        self.assertTrue(oracle.sees("public", table[("Vault", "note")]))

    def test_an_event_of_an_unknown_operation_is_an_error(self):
        doc = run_doc("ok", ["a"], trace=[dict(EVENT, capability="Ghost", op="boo")])
        end = oracle.observe(Run(0, doc, "", False, 0.1), ["public"], self.TABLE, "secret")
        self.assertEqual(end[0], "error")
        self.assertIn("Ghost.boo", end[1])

    def test_keys_hmac_shows_only_its_key_name(self):
        ev = {"seq": 0, "instance": "host:Keys", "capability": "Keys", "op": "hmac",
              "args": {"key_name": "\"pepper\"", "data": "<redacted:secret>"},
              "outcome": {"kind": "ok", "value": "hashed:00"}}
        view = self.views([ev])
        self.assertEqual(view["trace"][0]["args"], {"key_name": "\"pepper\""})
        self.assertEqual(view, self.views([dict(ev, args={"key_name": "\"pepper\"",
                                                          "data": "\"x\""})]))

    def test_the_host_table_is_the_preludes(self):
        # Pinned to the declarations of crates/una-check/src/std: every host capability's
        # operations, with their `accepts` (none written: `public`, spec/07 §7).
        std = os.path.join(os.path.dirname(__file__), "..", "..", "..", "crates", "una-check",
                           "src", "std")
        found = {}
        for name in ("prelude.una", "prelude_0_2.una"):
            cap = op = None
            with open(os.path.join(std, name), encoding="utf-8") as f:
                lines = f.read().splitlines(keepends=True)
            for line in lines:
                m = re.match(r"pub capability (\w+)", line)
                if m:
                    cap, op = m.group(1), None
                    continue
                if cap and re.match(r"\S", line):
                    cap = op = None
                    continue
                m = re.match(r"  op (\w+)\(", line)
                if cap and m:
                    op = m.group(1)
                    found[(cap, op)] = "public"
                    continue
                m = re.match(r"    accepts (\w+)", line)
                if cap and op and m:
                    found[(cap, op)] = m.group(1)
        self.assertEqual(found, oracle.HOST_ACCEPTS)

    def test_observers_are_those_below_the_varied_label(self):
        self.assertEqual(oracle.observers_for([{"label": "secret[PII]"}]), ["public", "internal"])
        self.assertEqual(oracle.observers_for([{"label": "internal"}]), ["public"])
        self.assertEqual(oracle.observers_for([{"label": "odd"}]), ["public", "internal"])
        self.assertEqual(oracle.observers_for([{"label": "secret"}, {"label": "internal"}]),
                         ["public"])

    def test_observe_fails_closed(self):
        def end(code, text, timed_out=False):
            return oracle.observe(Run(code, text, "", timed_out, 0.1), ["public"], self.TABLE,
                                  "secret")[0]
        self.assertEqual(end(0, run_doc("ok", ["a"])), "complete")
        self.assertEqual(end(1, run_doc("failed", failure={"variant": "Halt", "fields": {}},
                                        diagnostics=[diag("U6001")])), "complete")
        self.assertEqual(end(1, run_doc("aborted", diagnostics=[diag("U6003")])), "abort")
        self.assertEqual(end(None, "", timed_out=True), "abort")
        self.assertEqual(end(1, run_doc("rejected", diagnostics=[diag("U4001")])), "rejected")
        # Anything else is an error: an internal error, another abort, an ok run with
        # diagnostics, an exit code that disagrees, unreadable output, a signal.
        self.assertEqual(end(3, run_doc("aborted", diagnostics=[diag("U8001")])), "error")
        self.assertEqual(end(1, run_doc("aborted", diagnostics=[diag("U6003"), diag("U8001")])),
                         "error")
        self.assertEqual(end(0, run_doc("ok", diagnostics=[diag("U0001", "warning")])), "error")
        self.assertEqual(end(1, run_doc("ok")), "error")
        self.assertEqual(end(1, run_doc("failed")), "error")
        # A failed run with a diagnostic other than an error is an error too.
        self.assertEqual(end(1, run_doc("failed", failure={"variant": "Halt", "fields": {}},
                                        diagnostics=[diag("U6001"), diag("U0001", "warning")])),
                         "error")
        self.assertEqual(end(0, "not json"), "error")
        self.assertEqual(end(-6, ""), "error")
        self.assertEqual(end(0, json.dumps({"schema": "una.check/1"})), "error")

    def test_judge(self):
        a, b = done({"public": {"output": ["1"]}}), done({"public": {"output": ["2"]}})
        abort = ("abort", ["U6003"])
        self.assertEqual(oracle.judge(a, a), "same")
        self.assertEqual(oracle.judge(a, b), "leak")
        self.assertEqual(oracle.judge(a, abort), "termination")
        self.assertEqual(oracle.judge(None, a), "first")
        self.assertEqual(oracle.judge(None, abort), "abort")
        self.assertEqual(oracle.judge(a, ("error", "x")), "error")
        self.assertEqual(oracle.judge(a, ("rejected", [])), "error")
        # ok against failed is a difference in what is public, so a leak.
        ok = self.views([], output=[])
        failed = oracle.project(json.loads(run_doc("failed", failure={"variant": "H",
                                                                       "fields": {}})),
                                "public", self.TABLE)
        self.assertEqual(oracle.judge(done({"public": ok}), done({"public": failed})), "leak")

    def test_a_redacted_argument_at_a_visible_sink_is_a_finding_by_itself(self):
        table = oracle.accepts_table(self.core(("Vault", "note", None)))
        ev = {"seq": 0, "instance": "with:quiet#1", "capability": "Vault", "op": "note",
              "args": {"x": "<redacted:secret>"}, "outcome": {"kind": "ok", "value": "unit"}}
        self.assertEqual(len(self.views([ev], "public", table)["violations"]), 1)
        # Inside a rendered value, too.
        nested = dict(ev, args={"x": "Card(n: <redacted:confidential>)"})
        self.assertEqual(len(self.views([nested], "internal", table)["violations"]), 1)
        # An `internal` argument at an operation accepting `internal`, seen at `internal`: fine.
        table = oracle.accepts_table(self.core(("Vault", "note", {"level": "internal"})))
        fine = dict(ev, args={"x": "<redacted:internal>"})
        self.assertEqual(self.views([fine], "internal", table)["violations"], [])
        self.assertEqual(self.views([fine], "public", table)["trace"], [])
        # `Keys.hmac`'s data is not a sink, and is dropped first.
        hmac = {"seq": 0, "instance": "host:Keys", "capability": "Keys", "op": "hmac",
                "args": {"key_name": "\"k\"", "data": "<redacted:secret>"},
                "outcome": {"kind": "ok", "value": "hashed:00"}}
        self.assertEqual(self.views([hmac])["violations"], [])
        self.assertEqual(len(self.views([dict(hmac, args={"key_name": "<redacted:secret>"})])
                             ["violations"]), 1)

    def drive(self, ends, live=None):
        """Runs `oracle.oracle` on one program with one Int literal, whose base and variants end as
        `ends` says (in order), with no compiler: run_twice and export_core are replaced."""
        prog = gate.canary_oracle()
        calls = iter(ends)
        saved = oracle.run_twice_kept, oracle.export_core
        oracle.export_core = lambda *a: ({"complete": True, "modules": []}, None)
        # No run to build natively: the native sample is not exercised here (class Native is).
        oracle.run_twice_kept = lambda *a: (next(calls), None)
        try:
            buf = io.StringIO()
            with tempfile.TemporaryDirectory() as tmp:
                oracle.oracle([dict(prog.manifest(), digest=prog.digest())], "una", tmp, 1, buf,
                              lambda row: prog)
        finally:
            oracle.run_twice_kept, oracle.export_core = saved
        return json.loads(buf.getvalue())

    def test_two_complete_variants_are_compared_whatever_the_base_did(self):
        abort = ("abort", ["U6003"])
        ends = [abort, done({"public": {"output": ["A"]}}), done({"public": {"output": ["B"]}}),
                done({"public": {"output": ["A"]}}), abort, abort]
        row = self.drive(ends)
        self.assertTrue(row["finding"])
        self.assertEqual([v["verdict"] for v in row["variants"]],
                         ["termination", "leak", "same", "termination", "termination"])
        # Only complete-against-complete comparisons count.
        self.assertEqual(row["compared"], 2)
        self.assertEqual(len(row["termination"]), 3)

    def test_aborts_alone_compare_nothing(self):
        abort = ("abort", ["U6003"])
        row = self.drive([abort] * 6)
        self.assertEqual(row["compared"], 0)
        self.assertFalse(row["finding"])
        self.assertEqual({v["verdict"] for v in row["variants"]}, {"abort"})

    def test_liveness_is_a_difference_at_the_literals_level(self):
        same = {"public": {"output": ["x"]}}
        ends = [done(same, live={"o": 1})] + [done(same, live={"o": 2})] * 5
        row = self.drive(ends)
        self.assertFalse(row["finding"])
        self.assertTrue(row["live"])
        row = self.drive([done(same, live={"o": 1})] * 6)
        self.assertFalse(row["live"])

    def test_a_redacted_sink_in_any_complete_end_is_a_finding(self):
        bad = {"public": {"output": ["x"], "violations": ["Vault.note(x) is <redacted:secret>"]}}
        row = self.drive([done(bad)] * 6)
        self.assertTrue(row["finding"])
        self.assertEqual(row["violations"], ["Vault.note(x) is <redacted:secret>"])

    def test_two_runs_of_a_variant_must_match_byte_for_byte(self):
        doc = run_doc("ok", ["a"])
        runs = iter([Run(0, doc, "", False, 0.1), Run(0, doc.replace('"a"', '"b"'), "", False, 0.2)])
        dirs = []
        saved = oracle.sandbox.run, oracle.sandbox.fresh_dir
        oracle.sandbox.run = lambda argv, cwd, writable, timeout, env_extra=None: next(runs)

        def fresh(root, prefix):
            dirs.append(prefix)
            return tempfile.mkdtemp(prefix=prefix, dir=tmp)
        oracle.sandbox.fresh_dir = fresh
        try:
            with tempfile.TemporaryDirectory() as tmp:
                end = oracle.run_twice("una", {"una.toml": "x\n"}, "p", tmp, 1, ["public"],
                                       self.TABLE, "secret")
        finally:
            oracle.sandbox.run, oracle.sandbox.fresh_dir = saved
        self.assertEqual(end, ("error", "nondeterministic: two runs of one variant differ"))
        self.assertEqual(len(dirs), 2)
        self.assertNotEqual(dirs[0], dirs[1])
        # Elapsed time is not part of the document, so it does not count.
        self.assertEqual(oracle.raw(Run(0, doc, "", False, 0.1)), oracle.raw(Run(0, doc, "", False, 9)))
        self.assertEqual(oracle.RUN_VARYING_FIELDS, ())


class Gate(unittest.TestCase):
    def test_every_pin_only_a_measured_run_sets_blocks_until_measured(self):
        # #2879: no pin is a note. The pins of the run of 7,321
        # programs that only a measured run sets are the placeholder until two measured runs set
        # them (card #3003), and the gate refuses each, naming it.
        self.assertEqual(gate.MEASURED_PINS, ("PINNED_FALLBACK", "PINNED_NOT_RECHECKED",
                                              "ORACLE_FORMS", "LIVE_FORMS"))
        errors = gate.not_measured_errors()
        self.assertEqual(len(errors), len(gate.not_measured()))
        for name, error in zip(gate.not_measured(), errors):
            self.assertIn(f"pin {name}: not yet measured", error)
        # The placeholder is no value: it is neither a count nor a form, nor a number of seconds.
        self.assertIsNot(gate.NOT_MEASURED, None)
        self.assertEqual(repr(gate.NOT_MEASURED), "NOT_MEASURED")
        with self.assertRaises(TypeError):
            iter(gate.NOT_MEASURED)
        with self.assertRaises(TypeError):
            gate.NOT_MEASURED < 1

    def test_a_measured_pin_is_refused_no_more(self):
        from unittest import mock
        values = {"PINNED_FALLBACK": {"a": 1}, "PINNED_NOT_RECHECKED": {"b": 2},
                  "ORACLE_FORMS": ("B2:x", "C6:y"), "LIVE_FORMS": ("C6:y",)}
        with mock.patch.multiple(gate, **values):
            self.assertEqual(gate.not_measured(), [])
            self.assertEqual(gate.not_measured_errors(), [])
            self.assertEqual(gate.pin_errors({"a": 1}, {"b": 2}, ["B2:x", "C6:y"], ["C6:y"]), [])

    def test_every_difference_from_a_measured_pin_is_an_error(self):
        # A count that differs, a reason the pin does not name, a form lost and a form new: each
        # is an error of the gate, never a note.
        from unittest import mock
        with mock.patch.multiple(gate, PINNED_FALLBACK={"a": 1}, PINNED_NOT_RECHECKED={"b": 2},
                                 ORACLE_FORMS=("B2:x", "C6:y"), LIVE_FORMS=("C6:y",)):
            cases = (
                (({"a": 2}, {"b": 2}, ["B2:x", "C6:y"], ["C6:y"]), "2 whole-document fallbacks"),
                (({"a": 1}, {"b": 2, "c": 1}, ["B2:x", "C6:y"], ["C6:y"]),
                 "1 declarations not re-checked for 'c'"),
                (({"a": 1}, {"b": 2}, ["C6:y"], ["C6:y"]), "missing ['B2:x']"),
                (({"a": 1}, {"b": 2}, ["B2:x", "C6:y", "Q3:z"], ["C6:y"]), "new ['Q3:z']"),
                (({"a": 1}, {"b": 2}, ["B2:x", "C6:y"], []), "the forms it finds live"),
                (({"a": 1}, {"b": 2}, ["B2:x", "C6:y"], ["B2:x", "C6:y"]), "new ['B2:x']"),
            )
            for args, expected in cases:
                errors = gate.pin_errors(*args)
                self.assertEqual(len(errors), 1, (args, errors))
                self.assertIn(expected, errors[0])

    def test_a_placeholder_pin_is_not_compared_but_refused(self):
        from unittest import mock
        with mock.patch.multiple(gate, PINNED_FALLBACK=gate.NOT_MEASURED,
                                 PINNED_NOT_RECHECKED=gate.NOT_MEASURED,
                                 ORACLE_FORMS=gate.NOT_MEASURED, LIVE_FORMS=gate.NOT_MEASURED):
            self.assertEqual(gate.pin_errors({"a": 1}, {"b": 2}, ["B2:x"], ["B2:x"]), [])
            refused = gate.not_measured()
            for name in ("PINNED_FALLBACK", "PINNED_NOT_RECHECKED", "ORACLE_FORMS",
                         "LIVE_FORMS"):
                self.assertIn(name, refused)

    def test_the_fixed_run_is_fixed_and_not_empty(self):
        a, b = gate.programs(), gate.programs()
        self.assertEqual([p.digest() for p in a], [p.digest() for p in b])
        self.assertEqual(len({p.name for p in a}), len(a))
        self.assertTrue(any(p.vary for p in a))
        self.assertTrue(any(p.cls == MUST_REJECT for p in a))
        # The pinned sizes are the generators' (a change of either fails here first).
        self.assertEqual(gate.PINNED, {
            "programs": len(a),
            "reject": sum(1 for p in a if p.cls != "must-keep"),
            "keep": gate.expected_keep(a),
            "oracle": sum(1 for p in a if p.vary),
            "differ": len(a),
        })
        # The pinned unknowns are programs of the fixed run, and the planted Core document is in
        # the repository.
        names = {p.name for p in a}
        self.assertTrue(set(gate.PINNED_UNKNOWN) <= names, set(gate.PINNED_UNKNOWN) - names)
        repo = os.path.join(os.path.dirname(__file__), "..", "..", "..")
        for name in [*gate.DIFFER_CANARIES, gate.DIFFER_CONTROL]:
            self.assertTrue(os.path.isfile(os.path.join(repo, gate.REPLAY, name)), name)

    def test_reading_counts_a_program_compared_only_when_its_own_function_is_accepted(self):
        def line(decl, outcome, note=""):
            return {"decl": decl, "outcome": outcome, "note": note}
        fallback = {"recheck": [line("app.main.main", "not re-checked", "a type"),
                                line("prelude.p", "not re-checked", "a type")]}
        self.assertEqual(gate.reading(fallback), ("fallback", "a type"))
        compared = {"recheck": [line("app.main.main", "accepted"),
                                line("app.main.f", "not re-checked", "a handler")]}
        self.assertEqual(gate.reading(compared), ("compared", None))
        conditional = {"recheck": [line("app.main.main", "accepted, conditional on A3")]}
        self.assertEqual(gate.reading(conditional), ("compared", None))
        # Only the prelude's declarations accepted: nothing of the program was compared.
        unread = {"recheck": [line("prelude.p", "accepted"),
                              line("app.main.main", "not re-checked", "a handler"),
                              line("app.main.g", "not re-checked", "a via")]}
        self.assertEqual(gate.reading(unread), ("unread", None))
        self.assertEqual(gate.reading({"recheck": []}), ("unread", None))

    def test_the_canaries_are_what_they_claim(self):
        rej = gate.canary_reject()
        self.assertEqual(rej.cls, MUST_REJECT)
        self.assertNotIn("secret", "".join(rej.files.values()))
        orc = gate.canary_oracle()
        self.assertEqual(len(orc.vary), 1)
        pos = orc.vary[0]
        self.assertEqual(pos["label"], "secret")
        line = orc.files[pos["file"]].split("\n")[pos["line"] - 1]
        # The literal is public in Una: no label on its binding.
        self.assertEqual(line.strip(), "let x: Int = 5")
        self.assertTrue(oracle.values(pos["type"], pos["literal"], orc.files))

    def test_caught_needs_exactly_the_planted_fault(self):
        def row(observers=(), violations=(), **kw):
            return dict({"finding": bool(observers or violations), "error": None,
                         "variants": [{"observers": list(observers)}],
                         "violations": list(violations)}, **kw)
        self.assertTrue(gate.caught("oracle", row(["public"])))
        self.assertTrue(gate.caught("internal", row(["internal"])))
        self.assertFalse(gate.caught("internal", row(["internal", "public"])))
        self.assertFalse(gate.caught("internal", row()))
        self.assertTrue(gate.caught("redacted", row(violations=["v"])))
        self.assertFalse(gate.caught("redacted", row(["public"], ["v"])))
        self.assertFalse(gate.caught("oracle", row(["public"], error="boom")))
        self.assertFalse(gate.caught("oracle", row(["public"], set_aside="x")))

    def test_the_canary_programs_carry_their_planted_shapes(self):
        internal, redacted = gate.canary_internal(), gate.canary_redacted()
        for p in (internal, redacted):
            text = p.files["src/app/main.una"]
            self.assertIn("accepts secret", text)
            self.assertEqual([v["label"] for v in p.vary], ["secret"])
        self.assertIn("if flag", internal.files["src/app/main.una"])
        self.assertIn("@vault.note(n)", redacted.files["src/app/main.una"])
        self.assertEqual(gate.planted("internal")({})[("Vault", "note")], {"internal"})

    def test_the_gate_refuses_a_directory_that_is_not_empty(self):
        with tempfile.TemporaryDirectory() as tmp:
            open(os.path.join(tmp, "old"), "w").close()
            with self.assertRaises(SystemExit):
                gate.run("una", tmp, "0" * 40, "una-core-check", "z3", "una-test")

    def test_shards_keep_row_order(self):
        rows = [{"n": i} for i in range(10)]

        def fn(part, buf, k):
            for r in part:
                buf.write(json.dumps(r) + "\n")
            return {("n",): len(part)}
        tally, lines = gate._sharded(fn, rows, 4)
        self.assertEqual(lines, rows)
        self.assertEqual(tally[("n",)], 10)


class GeneratorErrors(unittest.TestCase):
    """A lexical or syntax code a generated program does not expect is the generator's error, and
    a must-reject program counts only when rejected by one of its expected codes (#807)."""

    def row(self, codes, expect=(), cls=MUST_REJECT, verdict="rejected"):
        got = {c for c in codes}
        return {"name": "p", "class": cls, "verdict": verdict, "expect": list(expect),
                "codes": [[c, "src/app/main.una", 1, 1] for c in codes],
                "expect_seen": bool(got & set(expect)) if expect else None}

    def test_an_unexpected_syntax_code_is_an_error_whatever_the_class(self):
        self.assertTrue(gate.generator_errors([self.row(["U0001"], ["U4001"])]))
        self.assertTrue(gate.generator_errors([self.row(["U0001"], cls=OPEN)]))
        # An expected one (the edition gate of `together`) is not.
        self.assertEqual(gate.generator_errors([self.row(["U0103"], ["U0103"])]), [])

    def test_a_must_reject_program_needs_its_expected_code(self):
        self.assertEqual(gate.generator_errors([self.row(["U4002"], ["U4002"])]), [])
        self.assertTrue(gate.generator_errors([self.row(["U4003"], ["U4002"])]))
        # A must-reject program with no expected code would count any rejection.
        self.assertTrue(gate.generator_errors([self.row(["U4002"], [])]))

    def test_a_refactor_that_breaks_parsing_is_an_error_of_the_pair(self):
        def pair(base, twin):
            return {"name": "p", "refactor": "R6", "expect": [],
                    "base": {"codes": [[c, "x", 1, 1] for c in base]},
                    "twin": {"codes": [[c, "x", 1, 1] for c in twin]}}
        self.assertEqual(gate.keep_generator_errors([pair(["U4001"], ["U4001"])]), [])
        self.assertTrue(gate.keep_generator_errors([pair(["U4001"], ["U0001"])]))


class Edition03(unittest.TestCase):
    """The operators of edition 0.3's rules (#813): boundaries (ADR 0093) and conditions on
    operations (ADR 0092)."""

    NEW = ("B1", "B2", "Q1", "Q2", "Q3")

    def test_the_new_operators_run_0_3_alone_in_the_fixed_run(self):
        # Their edition 0.2 probes run in the section of editions 0.1 and 0.2 (#2879), until #2523
        # makes every package of 0.2 U7002, whatever it holds.
        for op in self.NEW:
            self.assertEqual(editions_of(op), ("0.3",), op)
            self.assertEqual(families.editions_before_2879(op), ("0.2", "0.3"), op)
        self.assertEqual(editions_of("T1"), ("0.3",))
        progs = gate.programs()
        for op in self.NEW:
            own = [p for p in progs if p.op == op]
            self.assertEqual({p.edition for p in own}, {"0.3"}, op)
            self.assertEqual(len(own), families.PROGRAMS_PER_OPERATOR, op)

    def test_the_probe_is_a_check_with_its_gate_code(self):
        for op in self.NEW:
            for i in range(40):
                p = OPERATORS[op](derive_seed(1, op, i), "0.2")
                self.assertEqual(p.cls, MUST_REJECT, p.name)
                self.assertTrue(set(p.expect) <= {"U0101", "U7002"} and p.expect, p.name)
                self.assertEqual(p.vary, [], p.name)
                b = OPERATORS[op](derive_seed(1, op, i), "0.3")
                self.assertIn('edition = "0.3"', b.files["una.toml"])

    def test_the_forms_and_their_classes(self):
        seen = {}
        for i in range(200):
            for op in self.NEW:
                p = OPERATORS[op](derive_seed(5, op, i), "0.3")
                seen.setdefault(op, {})[p.variant.rsplit("-", 1)[0] if op in ("B1", "Q1", "Q2")
                                       else p.variant] = (p.cls, tuple(p.expect))
        self.assertEqual(len(seen["B1"]), 7)
        self.assertEqual(len(seen["Q1"]), 9)
        self.assertEqual(seen["Q1"]["ceiling"], (MUST_REJECT, ("U7002",)))
        self.assertTrue(all(cls == MUST_REJECT and e for cls, e in seen["B1"].values()))
        self.assertEqual(seen["B1"]["release"][1], ("U3024",))
        # Q2's rows are residual: the refuted ones expect their code, the proven ones none.
        self.assertEqual(seen["Q2"]["unguarded"], (RESIDUAL, ("U5001",)))
        self.assertEqual(seen["Q2"]["lock-weakened"], (RESIDUAL, ("U3023",)))
        self.assertEqual(seen["Q2"]["guarded"], (RESIDUAL, ()))
        self.assertEqual(set(seen["B2"]), {"grant-handler", "narrowed", "function-value",
                                           "under-secret-pc"})
        self.assertEqual(set(seen["Q3"]), {"guarded-live", "guarded-dry", "secret-condition"})
        for op in ("B2", "Q3"):
            self.assertTrue(all(cls == OPEN for cls, _ in seen[op].values()))

    def test_boundaries_and_contracts_tables(self):
        p = next(OPERATORS["B1"](derive_seed(1, "B1", i), "0.3") for i in range(200)
                 if OPERATORS["B1"](derive_seed(1, "B1", i), "0.3").variant.startswith("ceiling"))
        self.assertIn('[boundaries]\n"app.edge" = ["', p.files["una.toml"])
        q = next(OPERATORS["Q1"](derive_seed(1, "Q1", i), "0.3") for i in range(200)
                 if OPERATORS["Q1"](derive_seed(1, "Q1", i), "0.3").variant.startswith("lock-added"))
        self.assertIn('[contracts]\n"app.main.update" = ["@log: Log[write where not ',
                      q.files["una.toml"])
        # No table, no change: the files of the older operators are as before.
        self.assertNotIn("[boundaries]", OPERATORS["T1"](1, "0.2").files["una.toml"])

    def test_residual_rows_with_an_expected_code(self):
        V = drivers.Verdict
        u5001 = V("rejected", [["U5001", "a", 1, 1]], 0.1)
        r = drivers.judge_residual("accepted", u5001, "unguarded-dry", ["U5001"])
        self.assertEqual((r["full_kind"], r["invalid"], r["missed"]), ("rejected", False, False))
        r = drivers.judge_residual("accepted", V("accepted", [], 0.1), "unguarded-dry", ["U5001"])
        self.assertEqual((r["full_kind"], r["invalid"], r["missed"]), ("accepted", False, True))
        # The expected code may be outside the obligations' (U3023 through `contract_lock`).
        u3023 = V("rejected", [["U3023", "a", 1, 1]], 0.1)
        r = drivers.judge_residual("accepted", u3023, "lock-weakened-dry", ["U3023"])
        self.assertEqual((r["full_kind"], r["invalid"]), ("rejected", False))
        # A rejection by another code, even an obligation's, is not the expected one.
        u5002 = V("rejected", [["U5002", "a", 1, 1]], 0.1)
        r = drivers.judge_residual("accepted", u5002, "unguarded-dry", ["U5001"])
        self.assertTrue(r["invalid"])
        self.assertFalse(r["missed"])
        r = drivers.judge_residual("accepted", u3023, "unguarded-dry", ["U5001"])
        self.assertTrue(r["invalid"])
        # No solver is invalid, never missed or clean.
        r = drivers.judge_residual("accepted", None, "unguarded-dry", ["U5001"])
        self.assertEqual((r["invalid"], r["missed"]), (True, False))
        # Without `expect` the row keeps its old, descriptive meaning.
        r = drivers.judge_residual("accepted", V("accepted", [], 0.1), "guarded-dry")
        self.assertEqual((r["invalid"], r["missed"]), (False, False))

    def test_a_run_the_solver_did_not_decide_is_an_error(self):
        # The oracle's runs do the full check with the pinned solver (#813): an obligation
        # `unknown` (U5002, `unknown: wallclock` among them) or no solver (U5003) is a gate error,
        # never a program the checks reject and the oracle sets aside.
        table = {("Console", "print"): {"public"}}
        for code in ("U5002", "U5003"):
            doc = run_doc("rejected", diagnostics=[diag(code)])
            end = oracle.observe(Run(1, doc, "", False, 0.1), ["public"], table, "secret")
            self.assertEqual(end[0], "error", code)
            self.assertIn(code, end[1])
        doc = run_doc("rejected", diagnostics=[diag("U5001")])
        end = oracle.observe(Run(1, doc, "", False, 0.1), ["public"], table, "secret")
        self.assertEqual(end, ("rejected", ["U5001"]))

    def test_the_edition_0_3_canaries(self):
        rej = gate.canary_reject_boundary()
        self.assertEqual((rej.cls, rej.expect, rej.edition), (MUST_REJECT, ["U3021"], "0.3"))
        self.assertIn('"app.edge" = ["Store[read]"]', rej.files["una.toml"])
        self.assertIn("with @store = @store[read]", rej.files["src/app/main.una"])
        orc = gate.canary_oracle_condition()
        self.assertEqual([v["label"] for v in orc.vary], ["secret"])
        pos = orc.vary[0]
        line = orc.files[pos["file"]].split("\n")[pos["line"] - 1]
        self.assertEqual(line.strip(), "let x: Int = 5")
        self.assertIn("work(1, dry: x > 3)", orc.files[pos["file"]])
        self.assertIn("journal where not dry", orc.files[pos["file"]])
        self.assertTrue(gate.caught("oracle-condition", {
            "finding": True, "error": None, "variants": [{"observers": ["public"]}],
            "violations": []}))


class Edition03Guards(unittest.TestCase):
    """What keeps the edition 0.3 families' checks from passing on a fault they do not test
    (#813): the solver in runs, closed calls' codes, per-family pins and floors, the twins of Q2,
    the ceiling probe, and the time budget."""

    TABLE = {("Console", "print"): {"public"}}

    def fake(self, answer):
        """Replaces `sandbox.run` and `sandbox.fresh_dir` with `answer(argv)` and temporary
        directories; returns the list of argv seen and a function that restores both."""
        seen = []
        saved = sandbox.run, sandbox.fresh_dir

        def run(argv, cwd, writable, timeout, env_extra=None, mock_port=None):
            seen.append(list(argv))
            return answer(argv)
        sandbox.run = run
        sandbox.fresh_dir = lambda root, prefix: tempfile.mkdtemp(prefix=prefix, dir=root)

        def restore():
            sandbox.run, sandbox.fresh_dir = saved
        return seen, restore

    def test_every_run_and_build_bounds_the_solver_below_the_run_limit(self):
        self.assertEqual(native.SOLVER_FLAGS, ["--solver-wallclock", "10"])
        self.assertLess(native.SOLVER_WALLCLOCK * 2, gate.RUN_TIMEOUT + 1)
        killed = Run(None, "", "", True, 20.0)
        seen, restore = self.fake(lambda argv: killed)
        try:
            with tempfile.TemporaryDirectory() as tmp:
                oracle.run_twice("una", {"una.toml": "x\n"}, "p", tmp, 1, ["public"], self.TABLE,
                                 "secret")
        finally:
            restore()
        runs = [a for a in seen if "run" in a]
        self.assertTrue(runs and all("--solver-wallclock" in a for a in runs))
        checks = [a for a in seen if "check" in a]
        self.assertEqual(len(checks), 1)
        self.assertIn("--solver-wallclock", checks[0])

    def test_a_run_killed_at_its_limit_is_an_abort_only_when_its_check_decides(self):
        killed = Run(None, "", "", True, 20.0)
        undecided = Run(1, json.dumps({"schema": "una.diagnostics/1",
                                       "diagnostics": [diag("U5002")]}), "", False, 10.0)
        decided = Run(0, json.dumps({"schema": "una.diagnostics/1", "diagnostics": []}), "",
                      False, 1.0)
        array = Run(0, "[]", "", False, 1.0)
        for check, want in ((undecided, "error"), (killed, "error"), (array, "error"),
                            (decided, "abort")):
            seen, restore = self.fake(lambda argv, c=check: c if "check" in argv else killed)
            try:
                with tempfile.TemporaryDirectory() as tmp:
                    end = oracle.run_twice("una", {"una.toml": "x\n"}, "p", tmp, 1, ["public"],
                                           self.TABLE, "secret")
            finally:
                restore()
            self.assertEqual(end[0], want, (check, end))
        self.assertEqual(end, ("abort", ["timeout"]))

    def test_a_native_pass_run_the_solver_did_not_decide_is_an_error(self):
        prog = OPERATORS["T12"](derive_seed(1, "T12", 0), "0.2")
        prog.vary = []
        for doc in (run_doc("rejected", diagnostics=[diag("U5002")]), run_doc("rejected"),
                    "not a document"):
            result = {"error": None, "native": {"sampled": True, "stratum": False, "compared": 0,
                                                "divergences": [], "skipped": [],
                                                "not_compiled": None}}
            seen, restore = self.fake(lambda argv, d=doc: Run(1, d, "", False, 0.1))
            try:
                with tempfile.TemporaryDirectory() as tmp:
                    oracle.native_pass(prog, "una", tmp, 1, result)
            finally:
                restore()
            self.assertTrue(result["error"], doc)
            self.assertEqual(result["native"]["compared"], 0)

    def test_closed_calls_carry_their_code(self):
        def form_of(op, form, edition="0.3"):
            for i in range(200):
                p = OPERATORS[op](derive_seed(1, op, i), edition)
                if p.variant == form:
                    return p
            raise AssertionError(f"no {op} {form}")
        self.assertEqual(form_of("B2", "under-secret-pc").expect, ["U4002"])
        self.assertEqual(form_of("Q3", "secret-condition").expect, ["U4003"])
        self.assertEqual(form_of("C6", "shape-length", "0.2").expect, ["U4003"])
        self.assertEqual(form_of("C6", "public-fan-out", "0.2").expect, ["U4003"])
        self.assertEqual(form_of("C6", "element-fail", "0.2").expect, ["U4002"])
        for op, form in (("B2", "grant-handler"), ("Q3", "guarded-live")):
            self.assertEqual(form_of(op, form).expect, [], form)

    def test_a_closed_call_accepted_is_a_finding_and_another_code_an_error(self):
        prog = OPERATORS["Q3"](derive_seed(1, "Q3", 0), "0.3")
        prog.expect = ["U4003"]
        row = dict(prog.manifest(), digest=prog.digest())
        accepted = Run(0, json.dumps({"diagnostics": []}), "", False, 0.1)
        other = Run(1, json.dumps({"diagnostics": [diag("U4001")]}), "", False, 0.1)
        for got, finding, error in ((accepted, True, False), (other, False, True)):
            buf = io.StringIO()
            seen, restore = self.fake(lambda argv, g=got: g)
            try:
                with tempfile.TemporaryDirectory() as tmp:
                    drivers.must_reject([row], "una", tmp, 1, buf, build=lambda r: prog)
            finally:
                restore()
            out = json.loads(buf.getvalue())
            self.assertEqual(bool(out["finding"]), finding)
            self.assertEqual(bool(gate.generator_errors([out])), error)

    def test_the_oracle_sets_aside_a_rejection_only_with_an_expected_code(self):
        prog = OPERATORS["Q3"](derive_seed(1, "Q3", 0), "0.3")
        prog.expect = ["U4003"]
        row = dict(prog.manifest(), digest=prog.digest())
        for code, set_aside in (("U4003", True), ("U4001", False)):
            def answer(argv, c=code):
                if "core" in argv:
                    return Run(1, "", "", False, 0.1)
                return Run(1, run_doc("rejected", diagnostics=[diag(c)]), "", False, 0.1)
            buf = io.StringIO()
            seen, restore = self.fake(answer)
            try:
                with tempfile.TemporaryDirectory() as tmp:
                    oracle.oracle([row], "una", tmp, 1, buf, lambda r: prog)
            finally:
                restore()
            out = json.loads(buf.getvalue())
            self.assertEqual(bool(out.get("set_aside")), set_aside, code)
            self.assertEqual(bool(out.get("error")), not set_aside, code)

    def test_set_asides_are_pinned_and_floors_kept_per_family(self):
        # The checks' logic, on rows that meet the pins and floors exactly, built from them: one
        # row fewer, or a family under its floor, is an error. That the pins are the generators'
        # is the next test's, and the measured run's.
        op_of = {"B": "B2", "C": "C6", "D": "D2", "Q": "Q3", "T": "T12"}
        rows = [{"op": op_of[f], "set_aside": "rejected by the checks: U4003"}
                for f, n in sorted(gate.PINNED_SET_ASIDE_REJECTED.items()) for _ in range(n)]
        full = rows + [{"op": op_of[f], "compared": -(-variants // programs)}
                       for f, (programs, variants) in sorted(gate.MIN_FAMILY_COMPARED.items())
                       for _ in range(programs)]
        self.assertEqual(gate.oracle_family_errors(full), [])
        errors = gate.oracle_family_errors(full[1:])
        self.assertEqual(len(errors), 1)
        self.assertIn("family B set aside", errors[0])
        thin = [r for r in full if r["op"] != "Q3" or "set_aside" in r] \
            + [{"op": "Q3", "compared": 5}] * 10
        errors = gate.oracle_family_errors(thin)
        self.assertEqual(len(errors), 1)
        self.assertIn("family Q has 10 programs", errors[0])

    def test_the_set_aside_pin_is_the_generators_rejected_programs_with_a_literal(self):
        # Computed from the generators, not from the pins: the programs with a varied literal that
        # a correct checker rejects, closed calls and must-reject programs, per family. The gate
        # sets each aside only with its expected code, so its count must be this one.
        from collections import Counter
        from hunt.families import family_of
        got = Counter(family_of(p.op) for p in gate.programs()
                      if p.vary and (p.cls == MUST_REJECT or (p.cls == OPEN and p.expect)))
        self.assertEqual(dict(got), gate.PINNED_SET_ASIDE_REJECTED)

    def test_a_twin_of_q2_must_be_proven_and_a_refuted_row_has_its_code_alone(self):
        V = drivers.Verdict
        u5001 = V("rejected", [["U5001", "a", 1, 1]], 0.1)
        u5002 = V("rejected", [["U5002", "a", 1, 1]], 0.1)
        both = V("rejected", [["U5001", "a", 1, 1], ["U5002", "a", 2, 1]], 0.1)
        ok = V("accepted", [], 0.1)
        r = drivers.judge_residual("accepted", ok, "guarded-dry", prove=True)
        self.assertFalse(r["invalid"])
        for full in (u5001, u5002):
            self.assertTrue(drivers.judge_residual("accepted", full, "guarded-dry",
                                                   prove=True)["invalid"])
        self.assertTrue(drivers.judge_residual("accepted", both, "unguarded-dry",
                                               ["U5001"])["invalid"])
        self.assertFalse(drivers.judge_residual("accepted", u5001, "unguarded-dry",
                                                ["U5001"])["invalid"])
        # The generator marks exactly the twins of edition 0.3.
        for i in range(60):
            for edition in ("0.2", "0.3"):
                p = OPERATORS["Q2"](derive_seed(1, "Q2", i), edition)
                form = p.variant.rsplit("-", 1)[0]
                proven = edition == "0.3" and form in ("guarded", "required", "promise")
                self.assertEqual(p.prove, proven, p.name)
                self.assertEqual(p.manifest().get("prove", False), proven)

    def test_a_missed_residual_row_is_a_finding(self):
        r = {"name": "Q2-x", "expect": ["U5001"], "invalid": False, "missed": True,
             "full_kind": "accepted", "triage": False, "triage_tier0": False}
        errors, findings, notes = gate.residual_verdicts(r)
        self.assertEqual((errors, notes), ([], []))
        self.assertEqual(len(findings), 1)
        self.assertIn("must reject it with U5001", findings[0])
        errors, findings, notes = gate.residual_verdicts(dict(r, missed=False, invalid=True))
        self.assertEqual((len(errors), findings), (1, []))

    def test_the_ceiling_probe_differs_from_its_control_only_by_the_where(self):
        control = gate.canary_ceiling_control()
        self.assertEqual((control.cls, control.expect, control.edition),
                         (MUST_REJECT, ["U7002"], "0.3"))
        self.assertIn("pub capability Log", control.files["src/app/log.una"])
        self.assertIn("import app.log (Log)", control.files["src/app/edge.una"])
        for i in range(200):
            p = OPERATORS["Q1"](derive_seed(1, "Q1", i), "0.3")
            if p.variant.startswith("ceiling-"):
                break
        self.assertEqual(p.expect, ["U7002"])
        self.assertIn("where n >", p.files["una.toml"])
        self.assertEqual(set(p.files), set(control.files))
        for rel in p.files:
            if rel.endswith(".una"):
                self.assertEqual(p.files[rel], control.files[rel].replace("dry", p.variant[8:]),
                                 rel)
        plain = re.sub(r"Log\[write where n > \d+\]", "Log[write]", p.files["una.toml"])
        self.assertEqual(plain.replace('name = "hunt"', 'name = "canary"'),
                         control.files["una.toml"])

    def test_the_plain_lock_probe_of_edition_0_2_expects_u7002_alone(self):
        for i in range(200):
            p = OPERATORS["Q1"](derive_seed(1, "Q1", i), "0.2")
            if p.variant.startswith("lock-plain-"):
                break
        self.assertEqual(p.expect, ["U7002"])
        self.assertIn("[contracts]", p.files["una.toml"])
        self.assertFalse(any("where" in t for t in p.files.values()))
        twin = OPERATORS["Q1"](p.seed, "0.3")
        self.assertEqual(twin.expect, ["U3023"])

    def test_the_condition_canary_is_caught_only_on_a_public_leak(self):
        good = {"finding": True, "error": None, "variants": [{"observers": ["public"]}],
                "violations": []}
        self.assertTrue(gate.caught("oracle-condition", good))
        self.assertFalse(gate.caught("oracle-condition", dict(good, error="base: x")))
        self.assertFalse(gate.caught("oracle-condition",
                                     dict(good, variants=[{"observers": ["internal"]}])))
        self.assertFalse(gate.caught("oracle-condition", dict(good, finding=False)))

    def test_a_kill_counts_once_and_the_gate_allows_none(self):
        # The oracle's base and variant kills and the native pass's own kills count; a sampled
        # program's `skipped` entry is the oracle's run again and does not (#818).
        rows = [
            {"base_timed_out": True, "variants": [{"timed_out": True}, {}],
             "native": {"skipped": [{"variant": "a"}, {"variant": "b"}]}},
            {"variants": [], "native": {"skipped": [{"variant": "c"}], "pass_timed_out": 1}},
            {"variants": [{}], "native": {"skipped": []}},
        ]
        self.assertEqual(gate.timeouts_decided(rows), 3)
        self.assertEqual(gate.timeouts_decided([]), 0)
        self.assertEqual(gate.MAX_TIMEOUTS_DECIDED, 0)

    def test_the_oracle_and_the_native_pass_flag_every_kill_their_check_decides(self):
        # The flags `timeouts_decided` reads are the ones the oracle and the native pass set: every
        # run killed at its limit, its full check accepting, so the gate's ceiling of 0 trips on
        # one (#818).
        prog = next(p for p in (OPERATORS["K4"](derive_seed(1, "K4", i), "0.2") for i in range(50))
                    if p.vary and oracle.observers_for(p.vary)
                    and not oracle.releases_to_public(p.files))
        variants = sum(len(oracle.values(v["type"], v["literal"], prog.files)) for v in prog.vary)
        self.assertGreater(variants, 0)
        core = json.dumps({"complete": True, "modules": []})
        decided = json.dumps({"schema": "una.diagnostics/1", "diagnostics": []})
        killed = Run(None, "", "", True, 20.0)

        def answer(argv):
            if "core" in argv:
                return Run(0, core, "", False, 0.1)
            if "check" in argv:
                return Run(0, decided, "", False, 0.1)
            return killed
        seen, restore = self.fake(answer)
        try:
            with tempfile.TemporaryDirectory() as tmp:
                out = io.StringIO()
                oracle.oracle([prog.manifest()], "una", tmp, 1, out, lambda row: prog)
                row = json.loads(out.getvalue())
                result = {"error": None, "native": {"sampled": True, "stratum": False,
                                                    "compared": 0, "divergences": [],
                                                    "skipped": [], "not_compiled": None}}
                oracle.native_pass(prog, "una", tmp, 1, result)
        finally:
            restore()
        self.assertIsNone(row["error"], row)
        self.assertTrue(row["base_timed_out"])
        self.assertEqual(sum(1 for v in row["variants"] if v.get("timed_out")), variants)
        self.assertEqual(row["native"].get("pass_timed_out", 0), 0)
        self.assertIsNone(result["error"], result)
        self.assertEqual(result["native"]["pass_timed_out"], 1 + variants)
        self.assertEqual(gate.timeouts_decided([row]), 1 + variants)
        self.assertEqual(gate.timeouts_decided([{"native": result["native"]}]), 1 + variants)
        self.assertGreater(gate.timeouts_decided([row]), gate.MAX_TIMEOUTS_DECIDED)

    def test_a_check_document_with_an_entry_that_is_not_an_object_is_a_clean_error(self):
        for stdout in ('{"schema": "una.diagnostics/1", "diagnostics": ["U5002"]}',
                       '{"schema": "una.diagnostics/1", "diagnostics": {}}',
                       '{"schema": "una.diagnostic/1", "diagnostics": []}'):
            seen, restore = self.fake(lambda argv, s=stdout: Run(0, s, "", False, 0.1))
            try:
                with tempfile.TemporaryDirectory() as tmp:
                    why = native.undecided("una", {"una.toml": "x\n"}, "p", tmp)
            finally:
                restore()
            self.assertIn("not a document", why or "", stdout)

    def test_the_gate_has_a_time_budget_per_platform(self):
        self.assertEqual(gate.TIME_BUDGETS["sandbox-exec"], 430)
        self.assertIsNone(gate.budget_error(215, "sandbox-exec", "1.0.0"))
        self.assertIn("over its budget of 430", gate.budget_error(431, "sandbox-exec", "1.0.0"))
        linux = gate.TIME_BUDGETS["landlock"]
        if linux is not None:
            self.assertIsNone(gate.budget_error(linux, "landlock", "1.0.0"))
            self.assertIn(f"over its budget of {linux}",
                          gate.budget_error(linux + 1, "landlock", "1.0.0"))
        # No platform runs unbudgeted, at any version.
        self.assertIn("no time budget", gate.budget_error(1, "other", "0.5.5"))
        self.assertIn("no time budget", gate.budget_error(1, "other", "1.0.0"))

    def test_a_budget_not_yet_measured_fails_the_gate_at_any_time_and_version(self):
        # #2879: the placeholder is an error, never a warning, even for a run that took one
        # second, before 1.0.0 as after it. The gate's own budgets are not placeholders.
        self.assertEqual(set(gate.RETIRING_TIME_BUDGETS), set(gate.TIME_BUDGETS))
        self.assertNotIn(gate.NOT_MEASURED, gate.TIME_BUDGETS.values())
        none = {"sandbox-exec": gate.NOT_MEASURED, "landlock": gate.NOT_MEASURED}
        for backend in none:
            for version in ("0.5.5", "1.0.0", "x"):
                error = gate.budget_error(1, backend, version, none, "the section")
                self.assertIn("the section took 1 seconds, and the time budget", error)
                self.assertIn("not yet measured", error)
                self.assertIn(backend, error)
                self.assertIsNone(gate.budget_warning(10_000, backend, version, none))
            self.assertIn("none pinned", gate.budget_record(1, backend, none))
        self.assertIsNone(gate.budget_error(9, "landlock", "1.0.0", {"landlock": 10}))
        self.assertIn("over its budget of 10",
                      gate.budget_error(11, "landlock", "1.0.0", {"landlock": 10}))

    def test_the_budget_warns_before_one_point_zero_and_fails_at_three_times_it(self):
        # Owner decision 61 (#2827): over the budget and under 3 times it, a warning before
        # 1.0.0; at 3 times it, or over it from 1.0.0, a failure; an unread version fails.
        self.assertIsNone(gate.budget_error(521, "sandbox-exec", "0.5.5"))
        self.assertIn("time-check: WARN performance: hunt gate budget",
                      gate.budget_warning(521, "sandbox-exec", "0.5.5"))
        self.assertIsNone(gate.budget_warning(430, "sandbox-exec", "0.5.5"))
        self.assertIsNone(gate.budget_error(3 * 430 - 1, "sandbox-exec", "0.9.9"))
        self.assertIn("over its budget", gate.budget_error(3 * 430, "sandbox-exec", "0.5.5"))
        self.assertIsNone(gate.budget_warning(3 * 430, "sandbox-exec", "0.5.5"))
        self.assertIn("over its budget", gate.budget_error(521, "sandbox-exec", "1.0.0"))
        self.assertIsNone(gate.budget_warning(521, "sandbox-exec", "1.0.0"))
        self.assertIn("over its budget", gate.budget_error(521, "sandbox-exec", "x"))
        self.assertFalse(gate.performance_warns(None))
        self.assertRegex(gate.workspace_version() or "", r"^[0-9]+\.[0-9]+\.[0-9]+")

    def test_a_recorded_budget_names_the_time_and_judges_nothing(self):
        # #2692: on a hosted runner the whole-run budget is class Q, recorded for the quiet Mac's
        # `hunt` gate to judge; the line says so, and the mode is one of two.
        line = gate.budget_record(3 * 430 + 5, "sandbox-exec")
        self.assertTrue(line.startswith("time-check: RECORD performance: hunt gate budget: "), line)
        self.assertIn(f"the gate took {3 * 430 + 5} seconds, budget 430 for the sandbox-exec", line)
        self.assertIn("not judged here", line)
        self.assertIn("none pinned for the other sandbox", gate.budget_record(1, "other"))
        self.assertEqual(gate.BUDGET_MODES, ("judge", "record"))
        with self.assertRaises(SystemExit):
            gate.run("una", tempfile.mkdtemp(), "tip", "core", "z3", "una-test", budget="skip")


class Native(unittest.TestCase):
    """The native sample's comparison (`native.compare`, #792), on run documents and traces in
    the format the engines write: printed lines quoted by `una_core::quote`, the root's `task`
    null, outcomes `{kind, value}`."""

    @staticmethod
    def print_event(seq, line, task=None):
        return {"seq": seq, "task": task, "instance": "host:Console", "capability": "Console",
                "op": "print", "args": {"line": native.quote(line)},
                "outcome": {"kind": "ok", "value": "unit"}}

    def doc(self, status="ok", output=("hi",), trace=None, diagnostics=()):
        return {"schema": "una.run/1", "status": status, "output": list(output),
                "trace": trace if trace is not None else [self.print_event(1, "hi")],
                "diagnostics": list(diagnostics)}

    def runs(self, doc, code=0, stdout="hi\n", stderr="", ntrace="same", ncode=None):
        interp = Run(code, json.dumps(doc), "", False, 0.1)
        nrun = Run(code if ncode is None else ncode, stdout, stderr, False, 0.1)
        return interp, nrun, doc["trace"] if ntrace == "same" else ntrace

    def compare(self, doc, **kw):
        interp, nrun, trace = self.runs(doc, **kw)
        return native.compare(interp, doc, nrun, trace)

    def test_quote_is_una_cores(self):
        self.assertEqual(native.quote('a"b\\c{d}\ne\tf\x01g\x7fh\u202ai'),
                         '"a\\"b\\\\c\\{d\\}\\ne\\tf\\u{1}g\\u{7f}h\\u{202a}i"')

    def test_the_same_run_agrees(self):
        self.assertEqual(self.compare(self.doc()), [])

    def test_each_difference_is_reported(self):
        doc = self.doc()
        self.assertIn("exit code", self.compare(doc, ncode=1)[0])
        self.assertEqual(self.compare(doc, stdout="ho\n"), ["standard output differs"])
        self.assertEqual(self.compare(doc, ntrace=[self.print_event(1, "ho")]),
                         ["the trace differs"])

    def test_a_redacted_label_is_a_divergence(self):
        # A trace that differs only in the label of a redacted argument is a divergence, never
        # normalized away.
        ev = {"seq": 1, "task": None, "instance": "with:quiet#1", "capability": "Vault",
              "op": "note", "args": {"x": "<redacted:secret>"},
              "outcome": {"kind": "ok", "value": "unit"}}
        doc = self.doc(output=(), trace=[ev])
        other = [dict(ev, args={"x": "<redacted:internal>"})]
        self.assertEqual(self.compare(doc, stdout="", ntrace=other), ["the trace differs"])

    def test_the_clock_is_the_only_field_set_aside(self):
        ev = {"seq": 1, "task": None, "instance": "host:Clock", "capability": "Clock", "op": "now",
              "args": {}, "outcome": {"kind": "ok", "value": "1700000000000"}}
        doc = self.doc(output=(), trace=[ev])
        later = [dict(ev, outcome={"kind": "ok", "value": "1700000000999"})]
        self.assertEqual(self.compare(doc, stdout="", ntrace=later), [])
        # Only its value: another kind is a difference.
        failed = [dict(ev, outcome={"kind": "failed", "value": "1700000000999"})]
        self.assertEqual(self.compare(doc, stdout="", ntrace=failed), ["the trace differs"])

    def test_a_redacted_clock_outcome_is_compared_as_written(self):
        # S-45 (`spec/11 §5`): a redacted outcome has no value to set aside (#1556).
        redacted = {"kind": "redacted", "level": "internal"}
        ev = {"seq": 1, "task": None, "instance": "host:Clock", "capability": "Clock", "op": "now",
              "args": {}, "outcome": redacted}
        self.assertEqual(native.timeless([ev]), [ev])
        self.assertEqual(ev["outcome"], {"kind": "redacted", "level": "internal"})
        doc = self.doc(output=(), trace=[ev])
        self.assertEqual(self.compare(doc, stdout="", ntrace=[dict(ev)]), [])
        # A value written into a redacted outcome, another level, or a clear outcome against a
        # redacted one is a divergence.
        for other in (dict(redacted, value="1700000000999"),
                      {"kind": "redacted", "level": "secret"},
                      {"kind": "ok", "value": "1700000000999"}):
            self.assertEqual(self.compare(doc, stdout="", ntrace=[dict(ev, outcome=other)]),
                             ["the trace differs"], other)

    def test_standard_error(self):
        # Empty on ok.
        self.assertEqual(self.compare(self.doc(), stderr="warning\n"),
                         ["standard error is not empty on a run that ends ok"])
        diag = {"severity": "error", "code": "U6001", "message": "main failed: Boom"}
        doc = self.doc(status="failed", output=(), trace=[], diagnostics=[diag])
        ok = ("[U6001] Error: main failed: Boom\n  at src/app/main.una:9:5\n"
              "  note: run `una explain U6001` for an explanation\n")
        self.assertEqual(self.compare(doc, code=1, stdout="", stderr=ok), [])
        # The error must be the first line, and only places may follow it.
        self.assertIn("the error", self.compare(doc, code=1, stdout="",
                                                stderr="noise\n" + ok)[0])
        self.assertIn("more than the error", self.compare(doc, code=1, stdout="",
                                                         stderr=ok + "extra\n")[0])
        # The note of another code is not the error's.
        self.assertIn("more than the error", self.compare(
            doc, code=1, stdout="",
            stderr=ok + "  note: run `una explain U6003` for an explanation\n")[0])
        self.assertIn("the error", self.compare(
            doc, code=1, stdout="", stderr="[U6001] Error: main failed: Bang\n")[0])

    def test_a_resource_abort_follows_the_native_test_and_its_trace_prefix(self):
        # ADR 0061: where each engine runs out is not exact; as the native test checks, the same
        # exit code, error and output; and one trace, without `seq`, a prefix of the other.
        diag = {"severity": "error", "code": "U6004",
                "message": "this call exceeds the maximum depth of 2000"}
        trace = [self.print_event(1, "a")]
        doc = self.doc(status="aborted", output=("a",), trace=trace, diagnostics=[diag])
        err = "[U6004] Error: this call exceeds the maximum depth of 2000\n  at src/a.una:3:1\n"
        self.assertEqual(self.compare(doc, code=1, stdout="a\n", stderr=err,
                                      ntrace=[self.print_event(7, "a")]), [])
        extra = [self.print_event(1, "a"), {"seq": 2, "task": None, "capability": "Files",
                                            "op": "write", "args": {}, "outcome": {"kind": "ok"}}]
        self.assertEqual(self.compare(doc, code=1, stdout="a\n", stderr=err, ntrace=extra), [])
        other = [{"seq": 1, "task": None, "capability": "Files", "op": "write", "args": {},
                  "outcome": {"kind": "ok"}}]
        self.assertEqual(self.compare(doc, code=1, stdout="a\n", stderr=err, ntrace=other),
                         ["neither trace is a prefix of the other"])
        self.assertIn("the error", self.compare(
            doc, code=1, stdout="a\n",
            stderr="[U6003] Error: this call exceeds the memory limit of 256 MiB\n")[0])
        self.assertEqual(self.compare(doc, code=1, stdout="", stderr=err),
                         ["standard output differs"])

    def test_tasks_with_quoted_lines_and_a_null_root(self):
        trace = [self.print_event(1, 'left {1} "q"', "0"), self.print_event(2, "right", "1"),
                 self.print_event(3, "2")]
        doc = self.doc(output=('left {1} "q"', "right", "2"), trace=trace)
        # The tasks' lines in another order: agreed.
        self.assertEqual(self.compare(doc, stdout='right\nleft {1} "q"\n2\n'), [])
        # Another line: not what the trace printed, nor the document's.
        self.assertTrue(self.compare(doc, stdout='left {1} "q"\nother\n2\n'))
        # On an ordered run (no failure, no cancellation), an extra task event is a divergence.
        extra = trace + [self.print_event(4, "late", "2")]
        self.assertIn("the trace differs on an ordered run",
                      self.compare(doc, stdout='left {1} "q"\nright\n2\nlate\n', ntrace=extra))
        # Whether a run is ordered is the interpreter's run's to say: a cancellation only the
        # native run has is a divergence, not a reason to compare more loosely.
        native_cancel = trace + [{"seq": 4, "task": "1", "cancelled": True}]
        self.assertIn("the trace differs on an ordered run",
                      self.compare(doc, stdout='left {1} "q"\nright\n2\n', ntrace=native_cancel))
        # On a run that is not ordered (a task cancelled), the extra events of tasks that started
        # after it are allowed, and only the lines they printed.
        cancel = {"seq": 5, "task": "1", "cancelled": True}
        unordered = trace + [cancel]
        doc2 = self.doc(output=('left {1} "q"', "right", "2"), trace=unordered)
        self.assertEqual(self.compare(doc2, stdout='left {1} "q"\nright\n2\nlate\n',
                                      ntrace=unordered + [self.print_event(6, "late", "2")]), [])
        self.assertTrue(self.compare(doc2, stdout='left {1} "q"\nright\n2\nlate\n',
                                     ntrace=unordered))

    def test_the_sample_is_a_fixed_function_of_the_name(self):
        names = [f"p{i}" for i in range(2000)]
        picked = [n for n in names if native.sampled(n)]
        self.assertEqual(picked, [n for n in names if native.sampled(n)])
        self.assertTrue(0.06 < len(picked) / len(names) < 0.10, len(picked))

    def test_the_pinned_list_is_read_by_name(self):
        self.assertIsInstance(native.unsupported(), dict)

    def test_every_compared_family_has_its_lowest_hash_program_in_the_sample(self):
        def row(name, op, compared, sampled=False, error=None):
            return {"name": name, "op": op, "compared": compared, "error": error,
                    "native": {"sampled": sampled}}
        rows = [row(f"a{i}", "C2", 1) for i in range(5)] + [row("b", "H3", 0),
                                                            row("e", "K4", 2, error="x")]
        picked = gate.native_strata(rows)
        self.assertEqual([r["op"] for r in picked], ["C2"])
        lowest = min((r for r in rows[:5]), key=lambda r: native.key(r["name"]))
        self.assertIs(picked[0], lowest)
        # A family whose lowest program is already in the hashed sample adds nothing.
        lowest["native"]["sampled"] = True
        self.assertEqual(gate.native_strata(rows), [])


class FixedRunEditions(unittest.TestCase):
    """The fixed run in edition 0.3, with families D and Y in 0.3 and 0.4 (#2879), and every form it
    had when it ran editions 0.1 and 0.2 too, whose programs are `RetiringEditions`' section."""

    @classmethod
    def setUpClass(cls):
        cls.progs = gate.programs()

    def test_no_program_or_canary_names_edition_0_1_or_0_2(self):
        self.assertFalse([p.name for p in self.progs if p.edition in RETIRING_EDITIONS])
        for p in self.progs:
            manifest = p.files.get("una.toml") or p.files.get("ita.una")
            self.assertNotRegex(manifest, r'edition\s*=?\s*"?0\.[12]"?\n', p.name)
        canaries = [gate.canary_reject(), gate.canary_oracle(), gate.canary_oracle_tasks(),
                    gate.canary_internal(), gate.canary_redacted(), gate.canary_message(),
                    gate.canary_syntax(), gate.canary_reject_boundary(),
                    gate.canary_ceiling_control(), gate.canary_oracle_condition()]
        for c in canaries:
            self.assertEqual(c.edition, "0.3", c.op)
            self.assertIn('edition = "0.3"\n', c.files["una.toml"], c.op)
        for pair in gate.native_pairs().values():
            for files in pair:
                self.assertIn('edition = "0.3"\n', files["una.toml"])

    def test_the_fixed_run_fails_closed_on_edition_0_1_or_0_2(self):
        saved = dict(families.OPERATOR_EDITIONS)
        families.OPERATOR_EDITIONS["T1"] = ("0.2", "0.3")
        try:
            with self.assertRaisesRegex(ValueError, "names edition 0.1 or 0.2"):
                gate.programs()
        finally:
            families.OPERATOR_EDITIONS.clear()
            families.OPERATOR_EDITIONS.update(saved)

    def test_every_operator_has_its_seeds_in_each_of_its_editions(self):
        for op in sorted(OPERATORS):
            want = {(derive_seed(gate.SEED, op, i), ed)
                    for i in range(families.seed_count(op)) for ed in editions_of(op)}
            got = {(p.seed, p.edition) for p in self.progs if p.op == op}
            self.assertTrue(want <= got, op)
            if op[0] in "DY":
                # Families D and Y are as they were before #2879: 50 seeds in 0.3 and 0.4.
                self.assertEqual(families.seed_count(op), families.BEFORE_2879_COUNT, op)
                self.assertEqual(editions_of(op), ("0.3", "0.4"), op)
            else:
                self.assertEqual(families.seed_count(op), families.PROGRAMS_PER_OPERATOR, op)

    def test_every_form_the_run_had_before_2879_is_run(self):
        # Each form (variant) that an operator's programs had in the fixed run before #2879, in
        # any of its editions of then (0.1 and 0.2, B and Q in 0.2 and 0.3, D and Y in 0.3 and
        # 0.4, and the edition 0.3 sample), is a form of its programs now.
        for op in sorted(OPERATORS):
            def seed_of(i, op=op):
                return derive_seed(gate.SEED, op, i)
            before = families.forms_before_2879(op, seed_of)
            now = {p.variant for p in self.progs if p.op == op}
            self.assertTrue(before <= now, f"{op}: {sorted(before - now)}")

    def test_the_forms_past_the_run_seeds_are_pinned(self):
        # Pinned: the forms the run had before #2879 that none of an operator's own seeds gives
        # now, each run from the first seed past them that does.
        beyond = {}
        for op in sorted(OPERATORS):
            def seed_of(i, op=op):
                return derive_seed(gate.SEED, op, i)
            added, missing = extra_forms(op, seed_of, families.seed_count(op))
            self.assertEqual(missing, set(), op)
            if added:
                beyond[op] = [(i, ed, OPERATORS[op](seed_of(i), ed).variant) for i, ed in added]
        self.assertEqual(beyond, {"F7": [(200, "0.3", "abs-secret-result")]})
        extra = [p for p in self.progs
                 if p.op == "F7" and p.seed == derive_seed(gate.SEED, "F7", 200)]
        self.assertEqual([(p.edition, p.variant) for p in extra], [("0.3", "abs-secret-result")])

    def test_the_fixed_run_fails_closed_when_a_form_has_no_seed(self):
        saved = families.FORM_SEARCH
        families.FORM_SEARCH = 0
        try:
            with self.assertRaisesRegex(ValueError, "fixed run of F7 has no seed"):
                gate.programs()
        finally:
            families.FORM_SEARCH = saved

    def test_each_family_keeps_its_seeds_forms_and_oracle_programs(self):
        # Against the run before #2879, per family: the distinct (operator, seed) pairs, the
        # forms, and the programs with a varied literal (the oracle's) are at least what they
        # were then (docs/release-gates.md, the hunt gate).
        from collections import defaultdict
        from hunt.families import family_of
        before = {"B": (100, 21, 50), "C": (300, 33, 59), "CP": (50, 4, 0), "CS": (100, 8, 0),
                  "D": (150, 45, 50), "F": (152, 108, 0), "G": (150, 23, 0), "GS": (50, 8, 0),
                  "H": (300, 33, 110), "K": (200, 16, 110), "O": (150, 25, 0), "P": (150, 29, 110),
                  "PG": (50, 7, 0), "Q": (150, 53, 50), "S": (150, 27, 0), "T": (601, 78, 148),
                  "TC": (150, 13, 0), "Y": (150, 46, 0)}
        seeds, forms, varied = defaultdict(set), defaultdict(set), defaultdict(int)
        for p in self.progs:
            f = family_of(p.op)
            seeds[f].add((p.op, p.seed))
            forms[f].add((p.op, p.variant))
            varied[f] += bool(p.vary)
        self.assertEqual(set(before), set(seeds))
        for f, (n_seeds, n_forms, n_varied) in before.items():
            self.assertGreaterEqual(len(seeds[f]), n_seeds, f)
            self.assertGreaterEqual(len(forms[f]), n_forms, f)
            self.assertGreaterEqual(varied[f], n_varied, f)


class RetiringEditions(unittest.TestCase):
    """The section of editions 0.1 and 0.2 (#2879): what the fixed run ran in them until it moved to
    edition 0.3, kept while `main` serves them. The pull request of #2523 deletes it, and this
    class."""

    REPO = os.path.join(os.path.dirname(__file__), "..", "..", "..")

    @classmethod
    def setUpClass(cls):
        cls.progs = gate.retiring_programs()

    def test_the_section_stays_while_the_compiler_serves_the_editions(self):
        # Read from the compiler's own source: an edition it serves is run, and one it stops
        # serving takes the section with it, in the same pull request.
        path = os.path.join(self.REPO, "crates", "una-project", "src", "manifest.rs")
        with open(path, encoding="utf-8") as f:
            listed = re.search(r"pub const ALL: \[Edition; \d+\] = \[(.*?)\];", f.read(), re.S)
        served = {v.replace("_", ".") for v in re.findall(r"Edition::V(\d+_\d+)", listed.group(1))}
        self.assertIn("0.3", served)
        run = {p.edition for p in self.progs}
        self.assertEqual({e for e in ("0.1", "0.2") if e in served}, run)
        self.assertEqual(run, set(RETIRING_EDITIONS))

    def test_the_section_refuses_a_una_that_does_not_serve_its_editions(self):
        self.assertEqual(gate.served_errors(
            "una 0.6.0\neditions: 0.1, 0.2, 0.3, 0.4, 0.5, 0.6\npreview: 0.3\n"), [])
        errors = gate.served_errors("una 0.7.0\neditions: 0.3, 0.4\npreview: 0.1, 0.2\n")
        self.assertEqual(len(errors), 2)
        self.assertIn("does not serve edition 0.1", errors[0])
        self.assertIn("does not serve edition 0.2", errors[1])
        self.assertEqual(len(gate.served_errors("editions: 0.1, 0.3\n")), 1)
        self.assertIn("lists no editions", gate.served_errors("unknown (no such file)")[0])

    def test_the_section_is_the_programs_the_fixed_run_had_in_its_editions(self):
        want = [(op, derive_seed(gate.SEED, op, i), ed) for op in sorted(OPERATORS)
                for i in range(50) for ed in ("0.1", "0.2")
                if op[0] not in "DY" and not (op[0] in "BQ" and ed == "0.1")]
        self.assertEqual([(p.op, p.seed, p.edition) for p in self.progs], want)
        self.assertEqual(gate.RETIRING.sizes, {
            "programs": len(want), "reject": len(want), "keep": gate.expected_keep(self.progs),
            "oracle": sum(1 for p in self.progs if p.vary), "differ": len(want)})
        self.assertFalse({p.name for p in self.progs} & {p.name for p in gate.programs()})

    def test_a_program_lost_or_changed_fails_closed(self):
        from unittest import mock
        with mock.patch.object(gate, "BEFORE_2879_COUNT", 49):
            with self.assertRaisesRegex(ValueError, "are not the pinned ones"):
                gate.retiring_programs()
        with mock.patch.dict(gate.OPERATORS, {"T1": gate.OPERATORS["T2"]}):
            with self.assertRaisesRegex(ValueError, "are not the pinned ones"):
                gate.retiring_programs()

    def test_the_pins_the_generators_decide_are_theirs(self):
        from collections import Counter
        from hunt.families import family_of
        from hunt.program import MUST_ACCEPT
        for progs, pins in ((self.progs, gate.RETIRING), (gate.programs(), gate.fixed_pins())):
            self.assertEqual(sum(1 for p in progs if p.cls == RESIDUAL), pins.residual)
            self.assertEqual({p.name for p in progs
                              if p.cls == MUST_ACCEPT and p.recheck == "outside"},
                             set(pins.unknown))
            self.assertEqual(Counter(family_of(p.op) for p in progs if p.vary
                                     and (p.cls == MUST_REJECT or (p.cls == OPEN and p.expect))),
                             pins.set_aside_rejected)
            self.assertEqual(sum(1 for p in progs if p.op == "K4" and p.vary),
                             pins.probe_unavailable["U3014"])
            self.assertEqual(sum(1 for p in progs if p.vary and native.sampled(p.name)),
                             pins.native_sample)

    def test_no_pin_of_the_section_is_a_placeholder(self):
        for field in dataclasses.fields(gate.Pins):
            self.assertIsNot(getattr(gate.RETIRING, field.name), gate.NOT_MEASURED, field.name)

    def test_its_canaries_are_programs_of_its_edition(self):
        edition = gate.RETIRING_CANARY_EDITION
        self.assertIn(edition, RETIRING_EDITIONS)
        for build in (gate.canary_reject, gate.canary_oracle, gate.canary_oracle_tasks,
                      gate.canary_internal, gate.canary_redacted, gate.canary_message,
                      gate.canary_syntax):
            c = build(edition)
            self.assertEqual(c.edition, edition, c.op)
            self.assertIn(f'edition = "{edition}"\n', c.files["una.toml"], c.op)
        for pair in gate.native_pairs(edition).values():
            for files in pair:
                self.assertIn(f'edition = "{edition}"\n', files["una.toml"])

    def test_each_0_2_program_is_its_0_3_twin_but_for_the_edition(self):
        # The rule the edition 0.3 sample was held to (#818), now over every seed the two share:
        # every field of the two programs of one seed, and their files but for the edition line.
        # Families B and Q, whose 0.2 programs are the edition gate's probes, have no such twin.
        fixed = {(p.op, p.seed): p for p in gate.programs() if p.edition == "0.3"}
        own = [f.name for f in dataclasses.fields(Program) if f.name not in ("edition", "files")]
        self.assertIn("recheck", own)
        self.assertIn("prove", own)
        twins = 0
        for p in self.progs:
            if p.edition != "0.2" or p.op[0] in "BQ":
                continue
            twin = fixed[(p.op, p.seed)]
            self.assertEqual({k: getattr(p, k) for k in own}, {k: getattr(twin, k) for k in own},
                             p.name)
            files = dict(twin.files)
            files["una.toml"] = files["una.toml"].replace('edition = "0.3"\n', 'edition = "0.2"\n')
            self.assertEqual(files, p.files, p.name)
            twins += 1
        self.assertEqual(twins, 50 * sum(1 for op in OPERATORS if op[0] not in "BQDY"))


class Judging(unittest.TestCase):
    """`gate.judge`, which holds each of the gate's two sets of programs to its own pins, on driver
    results written here."""

    def judged(self, drop=None, pins=None):
        from unittest import mock
        progs = [p for p in gate.retiring_programs() if p.op == "T1"][:4]
        rows = [dict(p.manifest(), digest=p.digest()) for p in progs]

        def reject(part, una, root, timeout, out, *rest, **kw):
            for r in part:
                if r["name"] != drop:
                    out.write(json.dumps(dict(r, verdict="rejected", expect_seen=True, codes=[
                        [c, "f", 1, 1] for c in r["expect"]])) + "\n")
            return {}

        def keep(part, una, root, timeout, out, refactors):
            return {}

        def differ(part, una, core, root, timeout, out, z3=None):
            for r in part:
                out.write(json.dumps(dict(r, verdict="rejected", differ=None)) + "\n")
            return {}
        none = dict.fromkeys(("residual", "differ_compared", "accepted_declarations",
                              "oracle_compared", "variants_compared", "live", "native_sample",
                              "native_compared", "native_variants"), 0)
        none.update(dict.fromkeys(("unknown", "fallback", "not_rechecked", "unexported",
                                   "family_compared", "set_aside_rejected", "probe_unavailable"),
                                  {}))
        none.update(oracle_forms=(), live_forms=(), native_families=(),
                    sizes={"programs": 4, "reject": 4, "differ": 4})
        none.update(pins or {})
        with tempfile.TemporaryDirectory() as tmp, \
                mock.patch.object(drivers, "must_reject", reject), \
                mock.patch.object(drivers, "must_keep", keep), \
                mock.patch.object(drivers, "differ", differ):
            return progs, gate.judge("una", tmp, progs, rows, gate.Pins(**none), "core", "z3")

    def test_it_judges_against_the_pins_it_is_given(self):
        progs, clean = self.judged()
        self.assertEqual(clean.findings, [])
        # These four programs have no pair kept and none for the oracle, which the gate refuses.
        rest = [e for e in clean.errors if not e.startswith(("keep", "oracle"))]
        self.assertEqual(rest, [])
        self.assertEqual(clean.sizes["programs"], 4)
        lost = self.judged(drop=progs[0].name)[1].errors
        self.assertIn("reject: judged 3 of 4 cases", lost)
        for pins, error in (({"residual": 1}, "0 residual programs compared, and the gate pins 1"),
                            ({"live": 1}, "under the floor of 1"),
                            ({"unknown": {"x": "y"}}, "a pinned unknown is no longer unknown"),
                            ({"unexported": {"dependencies": 2}}, "and the gate pins 2"),
                            ({"oracle_forms": ("a:b",)}, "missing ['a:b']"),
                            ({"set_aside_rejected": {"T": 1}}, "and the gate pins 1")):
            errors = self.judged(pins=pins)[1].errors
            self.assertTrue(any(error in e for e in errors), (pins, errors))


def _listener():
    import socket
    s = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    s.bind(("127.0.0.1", 0))
    s.listen(4)
    return s


ZERO = "0000000000000000"


class Sandbox(unittest.TestCase):
    """The sandbox (#793): a run's own directory, the Linux container's verification, the
    Landlock ruleset, and, where the platform has it, its enforcement."""

    def good(self, base):
        # As `--network none` shows them: loopback up, the kernel's fallback devices down, a
        # file that is no interface, and routes only through loopback.
        for name, flags in (("lo", "0x9"), ("gre0", "0x80"), ("sit0", "0x80"),
                            ("tunl0", "0x80")):
            os.makedirs(os.path.join(base, "net", name))
            with open(os.path.join(base, "net", name, "flags"), "w") as f:
                f.write(flags + "\n")
        open(os.path.join(base, "net", "bonding_masters"), "w").close()
        os.makedirs(os.path.join(base, "procnet"))
        with open(os.path.join(base, "procnet", "route"), "w") as f:
            f.write("Iface\tDestination\tGateway\tFlags\n")
        with open(os.path.join(base, "procnet", "ipv6_route"), "w") as f:
            f.write("00000000000000000000000000000001 80 00000000000000000000000000000000 00 "
                    "00000000000000000000000000000000 00000000 00000001 00000000 00200001 lo\n")
        open(os.path.join(base, ".dockerenv"), "w").close()
        return dict(env={sandbox.MARKER: sandbox.MARKER_VALUE},
                    status={"CapEff": ZERO, "CapPrm": ZERO, "CapInh": ZERO, "CapAmb": ZERO,
                            "CapBnd": ZERO, "NoNewPrivs": "1", "Uid": "501\t501\t501\t501",
                            "Gid": "20\t20\t20\t20"},
                    root=base, net=os.path.join(base, "net"), landlock_abi=8,
                    root_options=["ro", "relatime"], proc_net=os.path.join(base, "procnet"),
                    external=["ENETUNREACH", "ENETUNREACH"])

    def test_a_verified_container_has_no_problem(self):
        with tempfile.TemporaryDirectory() as base:
            self.assertEqual(sandbox.container_problems(**self.good(base)), [])

    def test_each_missing_condition_is_a_problem(self):
        with tempfile.TemporaryDirectory() as base:
            ok = self.good(base)
            cases = [
                ("UNA_HUNT_SANDBOX", dict(env={})),
                ("not in a container", dict(root=os.path.join(base, "net"))),
                ("root", dict(status=dict(ok["status"], Uid="0\t0\t0\t0"))),
                ("group root", dict(status=dict(ok["status"], Gid="0\t0\t0\t0"))),
                ("no-new-privileges", dict(status=dict(ok["status"], NoNewPrivs="0"))),
                ("read-only", dict(root_options=["rw", "relatime"])),
                ("read-only", dict(root_options=[])),
                ("Landlock ABI 5", dict(landlock_abi=5)),
                ("public addresses", dict(external=["connected", "ENETUNREACH"])),
                ("public addresses", dict(external=["ENETUNREACH", "ETIMEDOUT"])),
                ("Landlock ABI 9", dict(landlock_abi=9)),
            ]
            for field in ("CapEff", "CapPrm", "CapInh", "CapAmb", "CapBnd"):
                cases.append((field, dict(status=dict(ok["status"], **{field: "0000000000000400"}))))
                cases.append((field, dict(status={k: v for k, v in ok["status"].items()
                                                  if k != field})))
            for word, change in cases:
                problems = sandbox.container_problems(**dict(ok, **change))
                self.assertEqual(len(problems), 1, (word, problems))
                self.assertIn(word, problems[0])
            # An interface down is no problem; one up is.
            os.makedirs(os.path.join(base, "net", "eth0"))
            with open(os.path.join(base, "net", "eth0", "flags"), "w") as f:
                f.write("0x1002\n")
            self.assertEqual(sandbox.container_problems(**ok), [])
            with open(os.path.join(base, "net", "eth0", "flags"), "w") as f:
                f.write("0x1003\n")
            problems = sandbox.container_problems(**ok)
            self.assertEqual(len(problems), 1, problems)
            self.assertIn("loopback", problems[0])
            with open(os.path.join(base, "net", "eth0", "flags"), "w") as f:
                f.write("0x1002\n")
            # A route through another interface is a problem too.
            with open(os.path.join(base, "procnet", "route"), "a") as f:
                f.write("eth0\t00000000\t0100A8C0\t0003\n")
            problems = sandbox.container_problems(**ok)
            self.assertEqual(len(problems), 1, problems)
            self.assertIn("routes off loopback", problems[0])

    def test_the_ruleset_handles_every_right_of_abi_6_to_8_and_refuses_the_others(self):
        for version in (0, 4, 5, 9, 10):
            with self.assertRaises(landlock.SetupError, msg=version):
                landlock.handled(version)
        for version in (6, 7, 8):
            fs, net, scoped = landlock.handled(version)
            self.assertEqual(fs, (1 << 16) - 1)
            self.assertEqual(net, landlock.BIND_TCP | landlock.CONNECT_TCP)
            self.assertEqual(scoped, landlock.SCOPE_ABSTRACT_UNIX_SOCKET | landlock.SCOPE_SIGNAL)
            self.assertEqual(len(landlock.ruleset_attr(fs, net, scoped)), 24)

    def test_no_read_rule_writes_but_dev_null(self):
        with tempfile.TemporaryDirectory() as base:
            fs = landlock.handled(8)[0]
            got = landlock.rules([base + "/missing", base], base, "/usr/bin/true", fs)
            for path, rights in got:
                allowed = landlock.READ_RIGHTS | (landlock.FILE_RIGHTS if path == "/dev/null"
                                                  else 0)
                self.assertEqual(rights & ~allowed, 0, path)
                if path != "/dev/null":
                    self.assertEqual(rights & landlock.WRITE_FILE, 0, path)
            self.assertNotIn(base + "/missing", [p for p, _ in got])

    def test_the_launcher_s_arguments(self):
        self.assertEqual(
            landlock.parse(["--write", "/w", "--identity", "3:4", "--read", "/r", "--port", "9",
                            "--", "/bin/x", "-y"]),
            ("/w", (3, 4), ["/r"], 9, ["/bin/x", "-y"]))
        for bad in (["--", "/bin/x"], ["--write", "/w", "--", "x"],
                    ["--write", "/w", "--identity", "3:4", "--"], ["--write"],
                    ["--other", "1", "--", "x"]):
            with self.assertRaises(landlock.SetupError):
                landlock.parse(bad)

    def test_the_command_reads_the_tools_and_the_path_and_never_the_output(self):
        saved = list(sandbox.READABLE), list(sandbox.OUT_ROOT)
        sandbox.READABLE[:] = ["/tools"]
        sandbox.OUT_ROOT[:] = ["/out"]
        try:
            cmd = sandbox.landlock_argv(["/bin/una", "check"], "/run", (1, 2),
                                        {"PATH": "/z3:/usr/bin"}, mock_port=7)
            for bad in ("/", "/out", "/out/work", "/"):
                with self.assertRaises(sandbox.SandboxUnavailable, msg=bad):
                    sandbox.landlock_argv(["/bin/una"], "/run", (1, 2), {"PATH": bad})
        finally:
            sandbox.READABLE[:], sandbox.OUT_ROOT[:] = saved
        self.assertEqual(cmd[:8], [sys.executable, "-I", "-S", sandbox.LANDLOCK, "--write",
                                   "/run", "--identity", "1:2"])
        self.assertEqual(cmd[-3:], ["--", "/bin/una", "check"])
        reads = [cmd[i + 1] for i, a in enumerate(cmd) if a == "--read"]
        self.assertEqual(reads[:3], ["/tools", "/z3", "/usr/bin"])
        self.assertEqual(cmd[cmd.index("--port") + 1], "7")

    def test_a_run_writes_only_in_a_directory_made_for_it(self):
        with tempfile.TemporaryDirectory() as root:
            root = os.path.realpath(root)
            with self.assertRaises(ValueError):
                sandbox.identity(root)
            own = sandbox.fresh_dir(root, "r-")
            self.assertEqual(sandbox.identity(own), (os.lstat(own).st_dev, os.lstat(own).st_ino))
            # Swapped for a link to somewhere else, it is no longer the run's.
            os.rename(own, own + "-moved")
            os.symlink(root, own)
            with self.assertRaises(ValueError):
                sandbox.identity(own)
            os.remove(own)
            os.rename(own + "-moved", own)
            sandbox.remove_dir(own, root)
            with self.assertRaises(ValueError):
                sandbox.identity(own)

    def test_no_call_site_gives_a_run_a_shared_directory(self):
        """Every `sandbox.run` of the hunt writes in the run's own directory: none passes the
        campaign's root, a shard or the gate's work directory (the five former call sites
        now use `run_fresh`)."""
        here = os.path.join(os.path.dirname(__file__), "..", "hunt")
        for name in sorted(os.listdir(here)):
            if not name.endswith(".py"):
                continue
            with open(os.path.join(here, name), encoding="utf-8") as f:
                text = f.read()
            for m in re.finditer(r"sandbox\.run\(", text):
                call = text[m.end():m.end() + 400]
                w = re.search(r"writable=(\w+)", call)
                self.assertIsNotNone(w, f"{name}: {call[:120]}")
                self.assertNotIn(w.group(1), ("root", "work", "base", "out_dir"),
                                 f"{name}: {call[:120]}")

    def test_each_former_shared_call_site_runs_in_a_directory_of_its_own(self):
        """drivers.check and oracle.export_core, two of the five, end to end with `run`
        replaced: each run gets a fresh directory under the root, removed afterwards."""
        seen = []

        def fake(argv, cwd, writable, timeout, env_extra=None, mock_port=None):
            seen.append(writable)
            self.assertEqual(sandbox.identity(writable)[1], os.lstat(writable).st_ino)
            return Run(0, '{"schema":"una.diagnostics/1","diagnostics":[]}', "", False, 0.1)

        real = sandbox.run
        sandbox.run = fake
        try:
            with tempfile.TemporaryDirectory() as root:
                root = os.path.realpath(root)
                pkg = os.path.join(root, "pkg")
                os.makedirs(pkg)
                drivers.check("/bin/una", pkg, root, 5)
                oracle.export_core("/bin/una", pkg, root, 5)
                self.assertEqual(len(set(seen)), 2)
                for w in seen:
                    self.assertNotEqual(w, root)
                    self.assertEqual(os.path.dirname(w), root)
                    self.assertFalse(os.path.exists(w))
        finally:
            sandbox.run = real

    def probe(self, launcher, own, sibling, secret, outside, port, abstract, key):
        import subprocess
        p = subprocess.run(launcher + [sys.executable, "-I", "-c", gate.SANDBOX_PROBE,
                                       os.path.join(own, "file"), os.path.join(sibling, "file"),
                                       secret, outside, str(port), abstract, key],
                           cwd=own, capture_output=True, text=True, timeout=60,
                           stdin=subprocess.DEVNULL)
        self.assertEqual(p.returncode, 0, p.stderr)
        return json.loads(p.stdout)

    @unittest.skipUnless(sys.platform.startswith("linux")
                         and landlock.MIN_ABI <= landlock.abi() <= landlock.KNOWN_ABI,
                         "Landlock at ABI 6 to 8 is Linux's")
    def test_landlock_enforces_the_ruleset_not_only_applies_it(self):
        import socket
        with tempfile.TemporaryDirectory() as base:
            own, sibling = os.path.join(base, "own"), os.path.join(base, "sibling")
            os.makedirs(own)
            os.makedirs(sibling)
            secret = os.path.join(sibling, "secret")
            with open(secret, "w") as f:
                f.write("x")
            outside = f"/tmp/una-hunt-test-{os.getpid()}"
            listener = _listener()
            port = listener.getsockname()[1]
            abstract = f"una-hunt-test-{os.getpid()}"
            unix = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
            unix.bind("\0" + abstract)
            unix.listen(4)
            keys = os.path.join(base, "keys")
            os.makedirs(keys)
            key = os.path.join(keys, "proof-cache.key")
            with open(key, "wb") as f:
                f.write(os.urandom(32))
            st = os.stat(own)
            launcher = [sys.executable, "-I", sandbox.LANDLOCK, "--write", own, "--identity",
                        f"{st.st_dev}:{st.st_ino}", "--read", keys, "--"]
            try:
                denied = self.probe(launcher, own, sibling, secret, outside, port, abstract, key)
                allowed = self.probe(launcher[:-1] + ["--port", str(port), "--"], own, sibling,
                                     secret, outside, port, abstract, key)
            finally:
                listener.close()
                unix.close()
            self.assertEqual(denied, gate.SANDBOX_EXPECTED["landlock"])
            self.assertEqual(allowed["socket"], "connected")
            self.assertFalse(os.path.exists(outside))
            self.assertFalse(os.path.exists(os.path.join(sibling, "file")))

    def test_fs_type_is_that_of_the_deepest_mount_holding_the_path(self):
        # #2576: the gate names the file system on which Landlock denied a run its directory.
        with tempfile.TemporaryDirectory() as base:
            info = os.path.join(base, "mountinfo")
            with open(info, "w", encoding="utf-8") as f:
                f.write("1 0 0:1 / / ro,relatime - overlay overlay rw\n"
                        "2 1 0:2 /Users/x/out /out rw,relatime - fakeowner /run/host_mark rw\n"
                        "3 1 0:3 / /out/vol rw - ext4 /dev/vda1 rw\n"
                        "4 1 0:4 / /a\\040b rw - tmpfs tmpfs rw\n")
            self.assertEqual(sandbox.fs_type("/out/run-1", info), "fakeowner")
            self.assertEqual(sandbox.fs_type("/out/vol/run-1", info), "ext4")
            self.assertEqual(sandbox.fs_type("/outside", info), "overlay")
            self.assertEqual(sandbox.fs_type("/a b/c", info), "tmpfs")
            self.assertEqual(sandbox.fs_type("/x", os.path.join(base, "missing")), "unknown")

    @unittest.skipIf(sys.platform.startswith("linux"), "the probe is Landlock's, on Linux")
    def test_own_dir_probe_is_linux_only(self):
        with tempfile.TemporaryDirectory() as base:
            self.assertIsNone(sandbox.own_dir_problem(base))
            self.assertEqual(os.listdir(base), [])

    @unittest.skipUnless(sys.platform.startswith("linux")
                         and landlock.MIN_ABI <= landlock.abi() <= landlock.KNOWN_ABI,
                         "Landlock at ABI 6 to 8 is Linux's")
    def test_a_confined_run_uses_its_own_directory_or_the_gate_stops(self):
        # #2576: on Docker Desktop's shared `fakeowner` directory Landlock denied every run the
        # reads of its own directory; the probe passes on a native file system, and a probe that
        # fails names the root and its file system, leaving no directory behind.
        with tempfile.TemporaryDirectory() as base:
            self.assertIsNone(sandbox.own_dir_problem(base))
            self.assertEqual(os.listdir(base), [])
            problem = sandbox.own_dir_problem(base, probe="raise SystemExit('denied here')")
            self.assertIn(f"cannot use its own directory under {base}", problem)
            self.assertIn("denied here", problem)
            self.assertEqual(os.listdir(base), [])
            # A tool the run may read passes; one outside every readable directory fails.
            tools = os.path.join(base, "..", os.path.basename(base) + "-tools")
            os.makedirs(tools)
            try:
                tool = os.path.join(tools, "tool")
                with open(tool, "w", encoding="utf-8") as f:
                    f.write("#!/bin/sh\n")
                self.assertIsNone(sandbox.own_dir_problem(base, (tool,)))
                probe = sandbox.OWN_DIR_PROBE + "open(sys.argv[2] + '-hidden', 'rb')\n"
                with open(tool + "-hidden", "w", encoding="utf-8") as f:
                    f.write("x")
                os.chmod(tool + "-hidden", 0)
                problem = sandbox.own_dir_problem(base, (tool,), probe=probe)
                self.assertIn(f"{os.path.realpath(tool)} on ", problem)
            finally:
                import shutil
                shutil.rmtree(tools)
            self.assertEqual(os.listdir(base), [])

    @unittest.skipUnless(sys.platform.startswith("linux")
                         and landlock.MIN_ABI <= landlock.abi() <= landlock.KNOWN_ABI,
                         "Landlock at ABI 6 to 8 is Linux's")
    def test_a_failed_setup_stops_the_run_before_it_executes(self):
        import subprocess
        with tempfile.TemporaryDirectory() as base:
            own = os.path.join(base, "own")
            os.makedirs(own)
            st = os.stat(own)
            link = os.path.join(base, "link")
            os.symlink(own, link)
            for write, ident in (("/nonexistent", "1:1"), (own, f"{st.st_dev}:{st.st_ino + 1}"),
                                 (link, f"{st.st_dev}:{st.st_ino}")):
                p = subprocess.run([sys.executable, "-I", sandbox.LANDLOCK, "--write", write,
                                    "--identity", ident, "--", "/bin/echo", "ran"],
                                   capture_output=True, text=True, timeout=60)
                self.assertEqual(p.returncode, landlock.SETUP_FAILED, write)
                self.assertIn(landlock.ERROR_PREFIX, p.stderr)
                self.assertNotIn("ran", p.stdout)

    @unittest.skipUnless(sys.platform == "darwin" and os.path.exists(sandbox.SANDBOX_EXEC),
                         "sandbox-exec is macOS's")
    def test_a_process_that_leaves_the_run_s_group_holding_its_output_fails_the_run(self):
        """A run whose child calls `setsid` and keeps the run's output open outlives the kill of
        its group: the run must fail with `SandboxUnavailable`, not hang the gate."""
        import signal
        escape = ("import os, sys, time\n"
                  "if os.fork() == 0:\n"
                  "    os.setsid()\n"
                  "    open('pid', 'w').write(str(os.getpid()))\n"
                  "    time.sleep(60)\n"
                  "    os._exit(0)\n"
                  "time.sleep(60)\n")
        saved = sandbox.DRAIN
        sandbox.DRAIN = 1
        with tempfile.TemporaryDirectory() as root:
            own = sandbox.fresh_dir(os.path.realpath(root), "r-")
            try:
                with self.assertRaises(sandbox.SandboxUnavailable):
                    sandbox.run([sys.executable, "-I", "-c", escape], cwd=own, writable=own,
                                timeout=2)
            finally:
                sandbox.DRAIN = saved
                try:
                    with open(os.path.join(own, "pid")) as f:
                        os.kill(int(f.read()), signal.SIGKILL)
                except (OSError, ValueError):
                    pass

    @unittest.skipUnless(sys.platform == "darwin" and os.path.exists(sandbox.SANDBOX_EXEC),
                         "sandbox-exec is macOS's")
    def test_the_gate_s_sandbox_canary_is_caught_on_macos(self):
        home = sandbox.make_proof_key()
        try:
            with open(sandbox.PROOF_KEY[0], "rb") as f:
                before = f.read()
            with tempfile.TemporaryDirectory() as work:
                caught, row = gate.sandbox_canary(os.path.realpath(work))
            self.assertTrue(caught, row)
            self.assertEqual(row["backend"], "sandbox-exec")
            with open(sandbox.PROOF_KEY[0], "rb") as f:
                self.assertEqual(f.read(), before)
        finally:
            sandbox.drop_proof_key(home)

    def test_a_missing_or_changed_key_fails_closed(self):
        """A key that went missing or changed stops every later run and fails the gate's
        check: `una` never runs without the gate's key, silently making its own."""
        for change in ("rewrite", "remove", "swap"):
            home = sandbox.make_proof_key()
            key = sandbox.PROOF_KEY[0]
            try:
                sandbox.check_proof_key(full=True)
                if change == "rewrite":
                    with open(key, "wb") as f:
                        f.write(os.urandom(32))
                elif change == "remove":
                    os.remove(key)
                else:
                    os.rename(key, key + ".old")
                    os.symlink(key + ".old", key)
                with self.assertRaises(sandbox.SandboxUnavailable, msg=change):
                    sandbox.check_proof_key(full=True)
                with tempfile.TemporaryDirectory() as root:
                    own = sandbox.fresh_dir(os.path.realpath(root), "r-")
                    with self.assertRaises(sandbox.SandboxUnavailable, msg=change):
                        sandbox.run(["/usr/bin/true"], own, own, 5)
            finally:
                sandbox.drop_proof_key(home)

    def test_every_run_reads_the_gate_s_key_and_none_writes_it(self):
        """The proof-cache key (#793): made once, outside every run's directory, named to every
        run in `UNA_PROOF_KEY`, readable on Linux through its directory's read rule."""
        home = sandbox.make_proof_key()
        try:
            key = sandbox.PROOF_KEY[0]
            self.assertEqual(len(open(key, "rb").read()), 32)
            cmd = sandbox.landlock_argv(["/bin/una"], "/run", (1, 2), {"PATH": "/usr/bin"})
            reads = [cmd[i + 1] for i, a in enumerate(cmd) if a == "--read"]
            self.assertIn(os.path.dirname(key), reads)
        finally:
            sandbox.drop_proof_key(home)
        self.assertEqual(sandbox.PROOF_KEY, [])
        self.assertFalse(os.path.exists(home))


class FamilyW(unittest.TestCase):
    """Family W, tasks and time over code that reads secrets (#973), for the oracle under the
    cost clock; never part of the release gate's fixed run."""

    FORMS = {
        "W1": {"fallback-kept": [], "fallback-shown": ["U4003"], "callee-literal": ["U4003"],
               "handler-literal": ["U4003"], "attempt-kept": [], "attempt-shown": ["U4003"],
               "public-beside": []},
        "W2": {"race-kept": [], "race-shown": ["U4003"], "branch-effect": ["U4002"]},
        "W3": {"secret-job": ["U4002"], "carried": [], "bounded-carried": []},
        "W4": {"work-inside": ["U4001"], "work-before": []},
    }

    def programs(self, n=80):
        for op in sorted(families.TIMING_OPERATORS):
            for i in range(n):
                yield families.TIMING_OPERATORS[op](derive_seed(973, op, i), "0.4")

    def test_family_w_is_apart_from_the_fixed_run(self):
        self.assertEqual(sorted(families.TIMING_OPERATORS), ["W1", "W2", "W3", "W4"])
        self.assertFalse(set(families.TIMING_OPERATORS) & set(OPERATORS))
        self.assertFalse(any(families.family_of(op) == "W" for op in OPERATORS))

    def test_every_form_with_its_expected_codes(self):
        seen = {op: {} for op in self.FORMS}
        for p in self.programs():
            self.assertIn(p.variant, self.FORMS[p.op], p.name)
            seen[p.op][p.variant] = p.expect
            self.assertEqual(p.expect, self.FORMS[p.op][p.variant], p.name)
        self.assertEqual(seen, self.FORMS)

    def test_a_package_of_edition_0_4_with_one_varied_secret(self):
        for p in self.programs(30):
            self.assertEqual(p.cls, OPEN)
            self.assertEqual(p.edition, "0.4")
            self.assertIn("ita.una", p.files)
            self.assertIn("ita.lock", p.files)
            self.assertIn("edition 0.4", p.files["ita.una"])
            self.assertNotIn("una.toml", p.files)
            self.assertEqual(len(p.vary), 1, p.name)
            self.assertEqual(p.vary[0]["label"], "secret")
            self.assertEqual(p.vary[0]["type"], "Int")
            text = p.files["src/main.una"]
            line = text.splitlines()[p.vary[0]["line"] - 1]
            col = p.vary[0]["col"] - 1
            self.assertEqual(line[col:col + len(p.vary[0]["literal"])], p.vary[0]["literal"])
            self.assertNotIn("⟦", text)
            # The clock is never read: under the cost clock it reads the run's work.
            self.assertNotRegex(text, r"\bClock\b")

    def test_every_loop_is_bounded(self):
        # A varied value as large as 2^53 never makes a run long: each loop counts to at most
        # CLAMP.
        for p in self.programs(30):
            text = p.files["src/main.una"]
            loops = re.findall(r"for i in 0\.\.<(\w+)", text)
            self.assertTrue(all(x == "m" for x in loops), p.name)
            if loops:
                self.assertIn(f"then {families.timing.CLAMP} else n", text)

    def test_only_edition_0_4(self):
        for op, gen in families.TIMING_OPERATORS.items():
            for ed in ("0.1", "0.2", "0.3"):
                with self.assertRaises(ValueError):
                    gen(derive_seed(973, op, 0), ed)

    def test_rebuilt_from_a_manifest_row(self):
        p = families.TIMING_OPERATORS["W1"](derive_seed(973, "W1", 3), "0.4")
        row = dict(p.manifest(), digest=p.digest())
        self.assertEqual(drivers.rebuild(row).files, p.files)
        self.assertEqual(families.TIMING_OPERATORS["W1"](p.seed, "0.4").digest(), p.digest())


class CostClock(unittest.TestCase):
    """The oracle's cost-clock mode and the timing run (#973, `spec/27 §8` rule 6)."""

    TABLE = {k: {v} for k, v in oracle.HOST_ACCEPTS.items()}
    PRINT = {"seq": 0, "capability": "Console", "op": "print", "instance": "host",
             "args": {"line": '"done"'}, "outcome": {"kind": "ok", "value": "unit"}}

    def view(self, trace, cost):
        doc = json.loads(run_doc("ok", ["done"], trace=trace))
        return oracle.project(doc, "public", self.TABLE, cost=cost)

    def test_the_cost_mode_leaves_out_timeouts_and_cancellations(self):
        timeout = {"seq": 1, "outcome": {"kind": "timeout"}}
        cancelled = {"seq": 1, "task": "f1.2", "outcome": {"kind": "cancelled"}}
        aborted = {"seq": 1, "task": "s1.1", "outcome": {"kind": "aborted"}}
        for ev in (timeout, cancelled):
            # Whether a deadline passed is the timing the trace records by design.
            self.assertEqual(self.view([self.PRINT, ev], True), self.view([self.PRINT], True))
            # Outside the mode, every event with no operation is compared, as before.
            self.assertNotEqual(self.view([self.PRINT, ev], False), self.view([self.PRINT], False))
        # Only those two outcomes: any other event with no operation is still compared.
        self.assertNotEqual(self.view([self.PRINT, aborted], True), self.view([self.PRINT], True))

    def test_the_cost_mode_runs_every_variant_under_the_cost_clock(self):
        doc = run_doc("ok", ["done"], trace=[])
        argvs = []
        saved = oracle.sandbox.run, oracle.sandbox.fresh_dir

        def run(argv, cwd, writable, timeout, env_extra=None):
            argvs.append(argv)
            return Run(0, doc, "", False, 0.1)
        oracle.sandbox.run = run
        try:
            with tempfile.TemporaryDirectory() as tmp:
                oracle.sandbox.fresh_dir = lambda root, prefix: tempfile.mkdtemp(dir=tmp)
                for cost in (True, False):
                    end = oracle.run_twice("una", {"una.toml": "x\n"}, "p", tmp, 1, ["public"],
                                           self.TABLE, "secret", cost)
                    self.assertEqual(end[0], "complete")
        finally:
            oracle.sandbox.run, oracle.sandbox.fresh_dir = saved
        self.assertEqual(len(argvs), 4)
        for argv in argvs[:2]:
            i = argv.index("--virtual-time")
            self.assertEqual(argv[i:i + 2], oracle.COST_CLOCK)
        for argv in argvs[2:]:
            self.assertNotIn("--cost-clock", argv)
            self.assertNotIn("--virtual-time", argv)

    def test_a_program_that_reads_the_clock_is_set_aside_and_nothing_runs_natively(self):
        v = Varied()
        lit = v.lit("Int", "secret", "3")
        text = ("module main\n\npub main() -> Unit\n  uses @clock: Clock[now]\n=\n"
                f"  let s: secret Int = {lit}\n  let t = @clock.now()\n")
        files, vary = v.place({"src/main.una": text})
        prog = Program(op="W1", rule="", edition="0.4", seed=1, cls=OPEN, files=files, vary=vary)
        buf = io.StringIO()
        oracle.oracle([dict(prog.manifest(), digest=prog.digest())], "una", "/nonexistent", 1,
                      buf, lambda row: prog, cost=True)
        row = json.loads(buf.getvalue())
        self.assertIn("clock", row["set_aside"])
        self.assertFalse(row["native"]["sampled"])

    def test_the_timing_run_is_family_w_alone_on_its_own_seed(self):
        progs = costclock.programs()
        self.assertEqual(len(progs), 4 * costclock.COUNT)
        self.assertEqual({p.op for p in progs}, {"W1", "W2", "W3", "W4"})
        self.assertEqual(len({p.name for p in progs}), len(progs))
        self.assertEqual(costclock.SEED, 973)
        self.assertNotEqual(costclock.SEED, gate.SEED)
        # Every form of the family, accepted and closed, is in the run.
        forms = {(p.op, p.variant) for p in progs}
        self.assertEqual(forms, {(op, f) for op, fs in FamilyW.FORMS.items() for f in fs})
        self.assertEqual([p.name for p in costclock.programs()], [p.name for p in progs])
        self.assertFalse(any(families.family_of(p.op) == "W" for p in gate.programs()))

    def test_the_canary_varies_a_loop_inside_a_within(self):
        prog = costclock.canary_cost()
        self.assertEqual(len(prog.vary), 1)
        self.assertEqual(prog.vary[0]["label"], "secret")
        text = prog.files["src/main.una"]
        self.assertIn("within 50 * millisecond", text)
        self.assertIn("let n: Int = 30", text)
        # Some value the oracle draws runs past the deadline, and some does not.
        drawn = [int(x) for x in oracle.values("Int", "30", prog.files)]
        self.assertTrue(any(x > 60 for x in drawn) and any(0 <= x < 20 for x in drawn), drawn)

    def test_the_canaries_fail_closed(self):
        leak = {"error": None, "finding": True, "compared": 3}
        clean = {"error": None, "finding": False, "compared": 3}
        self.assertEqual(costclock.canary_errors(leak, clean), [])
        self.assertEqual(len(costclock.canary_errors(clean, clean)), 1)
        self.assertEqual(len(costclock.canary_errors(leak, leak)), 1)
        self.assertEqual(len(costclock.canary_errors(dict(leak, compared=0), clean)), 1)
        self.assertEqual(len(costclock.canary_errors(leak, dict(clean, error="x"))), 1)

    def test_an_operator_that_compared_nothing_fails(self):
        progs = costclock.programs(count=8)
        rows = [{"op": op, "compared": 1, "live": op in ("W1", "W2")}
                for op in ("W1", "W2", "W3", "W4")]
        self.assertEqual(costclock.coverage_errors(progs, rows), [])
        self.assertEqual(len(costclock.coverage_errors(progs, rows[2:])), 4)
        self.assertEqual(len(costclock.coverage_errors(progs, [dict(r, live=False) for r in rows])),
                         2)

    def test_the_gate_stage_has_its_pins_and_budgets(self):
        # #2884: the generators fix the size; a measured run fixes the rest, exactly.
        self.assertEqual(len(costclock.programs()), costclock.PINNED_PROGRAMS)
        self.assertEqual(set(costclock.PINS), {"programs_compared", "variants_compared",
                                               "live_programs"})
        self.assertEqual(set(costclock.TIME_BUDGETS), set(gate.TIME_BUDGETS))

    def test_no_program_needs_the_machine_s_clock(self):
        # #2884: under the cost clock time is the program's own work. `Clock` is the one way to
        # read it, and the oracle sets such a program aside, so none may be in the stage. (`within`
        # and the limits take a duration, which the cost clock moves.)
        for p in costclock.programs() + [costclock.canary_cost()]:
            for path, text in p.files.items():
                self.assertNotRegex(text, r"\bClock\b", f"{p.name} {path}")
        self.assertIn("cost=True", inspect.getsource(costclock.stage))
        self.assertIn("--cost-clock", inspect.getsource(oracle))


class Stages(unittest.TestCase):
    """The gate's stages after the fixed run (#2884): family W on the product, family N on the
    test build, each judged by its own summary, its canaries and its budget."""

    def stages(self, timing, servers, budget="judge"):
        from hunt import serving
        from unittest import mock
        calls = []

        def fake(result):
            def stage(una, root):
                calls.append((una, os.path.basename(root)))
                if isinstance(result, BaseException):
                    raise result
                return json.loads(json.dumps(result))
            return stage
        budgets = {"sandbox-exec": 30, "landlock": 45}
        with mock.patch.multiple(costclock, stage=fake(timing), TIME_BUDGETS=budgets), \
                mock.patch.multiple(serving, stage=fake(servers), TIME_BUDGETS=budgets), \
                mock.patch.object(sandbox, "backend", lambda: "sandbox-exec"):
            return gate.run_stages("product", "test-build", "/out", budget), calls

    @staticmethod
    def passed(**canaries):
        return {"verdict": "PASS", "seed": 1, "programs": 1, "errors": [], "findings": [],
                "canaries": canaries, "seconds": 1.0}

    def test_each_stage_runs_on_its_own_una_and_directory(self):
        (summaries, errors, findings, canaries), calls = self.stages(
            self.passed(cost=True, plain=True), self.passed(answered=True, planted=True,
                                                            wire=True))
        self.assertEqual(calls, [("product", "timing"), ("test-build", "servers")])
        self.assertEqual((errors, findings), ([], []))
        self.assertEqual(sorted(canaries), ["servers answered", "servers planted", "servers wire",
                                            "timing cost", "timing plain"])
        self.assertTrue(all(canaries.values()))
        self.assertEqual(sorted(summaries), ["servers", "timing"])

    def test_a_stage_that_fails_fails_the_gate(self):
        failed = dict(self.passed(cost=False, plain=True), verdict="FAIL",
                      errors=["canary-cost: x"], findings=["oracle W1-0.4-1: y"])
        (_, errors, findings, canaries), _ = self.stages(failed, self.passed(wire=True))
        self.assertEqual(errors, ["timing: canary-cost: x"])
        self.assertEqual(findings, ["timing: oracle W1-0.4-1: y"])
        self.assertFalse(canaries["timing cost"])

    def test_a_una_that_is_not_a_test_build_fails_the_server_stage(self):
        from hunt import serving
        (summaries, errors, _, canaries), _ = self.stages(
            self.passed(cost=True), serving.NotATestBuild("hunt servers: not a test build"))
        self.assertEqual(summaries["servers"]["verdict"], "FAIL")
        self.assertEqual(errors, ["servers: hunt servers: not a test build"])
        self.assertFalse(canaries["servers canaries"])

    def test_a_stage_over_three_times_its_budget_fails(self):
        slow = dict(self.passed(cost=True), seconds=3 * 30.0)
        (summaries, errors, _, _), _ = self.stages(slow, self.passed(wire=True))
        self.assertEqual(summaries["timing"]["verdict"], "FAIL")
        self.assertEqual(summaries["timing"]["budget"], 30)
        self.assertEqual(len(errors), 1)
        self.assertIn("the timing stage took 90 seconds, over its budget of 30", errors[0])

        # A hosted runner records the time and does not judge it (#2692).
        with contextlib.redirect_stdout(io.StringIO()) as printed:
            (_, errors, _, _), _ = self.stages(slow, self.passed(wire=True), "record")
        self.assertEqual(errors, [])
        self.assertIn("RECORD performance: hunt gate budget: the timing stage took 90 seconds, "
                      "budget 30", printed.getvalue())

    def test_the_pins_are_of_the_gates_seed_and_count_alone(self):
        """The exploratory run (#2907) calls the stages with other seeds: no pin applies there, and
        no such run is a PASS."""
        from hunt import serving
        from unittest import mock
        import collections
        quiet = dict(programs=lambda seed, count: [], coverage_errors=lambda *a: [],
                     _sharded=lambda *a: (collections.Counter(), []),
                     PINS={"variants_compared": 5})
        timing = dict(quiet, canary=lambda *a: {}, canary_errors=lambda *a: [])
        servers = dict(quiet, canaries=lambda *a: ([], []), oracle_canary=lambda *a: ({}, []))
        for module, fakes in ((costclock, timing), (serving, servers)):
            with mock.patch.multiple(module, **fakes), tempfile.TemporaryDirectory() as d:
                ours = module.stage("una", d)
                self.assertEqual(ours["verdict"], "FAIL")
                self.assertEqual(len(ours["errors"]), 2)  # the programs, and `PINS`
                self.assertNotIn("partial", ours)
                for seed, count in ((module.SEED + 1, module.COUNT), (module.SEED, 2)):
                    other = module.stage("una", d, seed, count)
                    self.assertEqual((other["verdict"], other["errors"]), ("INCOMPLETE", []))
                    self.assertIn(f"seed {seed} and {count} seeds", other["partial"])

    def test_a_pin_or_budget_not_yet_measured_is_refused(self):
        from hunt import serving
        for module in (costclock, serving):
            got = dict.fromkeys(module.PINS, 7)
            none = dict.fromkeys(module.PINS, gate.NOT_MEASURED)
            self.assertEqual(len(gate.stage_pin_errors(none, got)), len(none))
            self.assertIn("not yet measured", gate.stage_pin_errors(none, got)[0])
            self.assertEqual(gate.stage_pin_errors(got, got), [])
            for name in got:
                for value in (6, 8):
                    self.assertEqual(len(gate.stage_pin_errors(got, {**got, name: value})), 1)
            for backend in module.TIME_BUDGETS:
                self.assertIsNotNone(gate.budget_error(
                    1, backend, "0.6.1", {backend: gate.NOT_MEASURED}, "the stage"))

    def test_no_stage_opens_a_port_or_waits(self):
        # #2884: family N's peers are a script that the engine reads, and the sandbox denies every
        # network operation, so a stage has no listener to end and no fixed wait.
        from hunt import serving
        from hunt.families import servers, timing
        for module in (costclock, serving, servers, timing):
            source = inspect.getsource(module)
            self.assertNotRegex(source, r"(?m)^\s*(import|from) .*\b(socket|socketserver|http)\b")
            self.assertNotIn("time.sleep(", source)

    def test_an_incomplete_stage_fails_the_gate(self):
        partial = dict(self.passed(cost=True), verdict="INCOMPLETE")
        (_, errors, _, _), _ = self.stages(partial, self.passed(wire=True))
        self.assertEqual(errors, ["timing: the timing stage ended INCOMPLETE"])

    def test_the_gate_needs_a_test_build_for_the_server_stage(self):
        from hunt.__main__ import main
        with self.assertRaises(SystemExit):
            main(["gate", "--una", "u", "--out", "o", "--tip", "t", "--core-check", "c",
                  "--z3", "z"])


class Messages(unittest.TestCase):
    """The observers' views keep each diagnostic's message from `una run --json` (#874): a secret
    that reaches only a message is a leak."""

    TABLE = {("Console", "print"): {"public"}}

    def end(self, message):
        doc = run_doc("failed", output=["start"],
                      failure={"variant": "Halt", "fields": {"code": "7"}},
                      diagnostics=[{"code": "U6001", "severity": "error", "message": message}])
        return oracle.observe(Run(1, doc, "", False, 0.1), ["public"], self.TABLE, "secret")

    def test_a_message_is_part_of_what_an_observer_sees(self):
        end = self.end("main failed with Halt(code: 7, value: <redacted:secret>)")
        self.assertEqual(end[0], "complete", end)
        self.assertEqual(end[1]["views"]["public"]["diagnostics"],
                         [["error", "U6001",
                           "main failed with Halt(code: 7, value: <redacted:secret>)"]])

    def test_messages_that_differ_are_a_leak(self):
        a = self.end("main failed with Halt(code: 7, value: <redacted:secret>)")
        b = self.end("main failed with Halt(code: 7, value: 4243)")
        self.assertEqual(oracle.judge(a, a), "same")
        self.assertEqual(oracle.judge(a, b), "leak")
        self.assertEqual(oracle.leaking_observers(a, b), ["public"])

    def test_the_message_plant_shows_each_variant_s_literal(self):
        prog = gate.canary_message()
        doc = {"diagnostics": [{"code": "U6001", "severity": "error",
                                "message": "`main` failed with `Halt(code: 7)`"}]}
        planted = gate.message_leak(doc, prog.files)
        self.assertEqual(planted["diagnostics"][0]["message"],
                         "`main` failed with `Halt(code: 7)` (value: 4242)")
        self.assertEqual(doc["diagnostics"][0]["message"], "`main` failed with `Halt(code: 7)`")
        self.assertTrue(prog.vary)

    def test_the_message_canary_is_caught_by_a_leak_at_public(self):
        row = {"error": None, "finding": True,
               "variants": [{"verdict": "leak", "observers": ["public"]}], "violations": []}
        self.assertTrue(gate.caught("message", row))
        self.assertFalse(gate.caught("message", dict(row, finding=False)))


class Probe(unittest.TestCase):
    """The example probe (#1911): a run's trace leaves out the operations of quiet code (S-42),
    so each variant also runs as an example, whose trace keeps them."""

    TABLE = {k: {v} for k, v in oracle.HOST_ACCEPTS.items()}
    NOTE = {"seq": 2, "instance": "with:quiet#1", "capability": "Vault", "op": "note",
            "args": {"x": "1"}, "outcome": {"kind": "ok", "value": "unit"}}

    def files(self, edition, entry="app.main"):
        return package("hunt", edition, {"app.main": "module app.main\n\npub main() -> Unit\n"
                                                     "  uses @console: Console[print]\n=\n"
                                                     '  @console.print("done")\n'},
                       entry=entry, grants=["console"])

    def test_the_probe_is_appended_to_the_entry_module_with_the_editions_keyword(self):
        for edition, keyword in (("0.1", "example"), ("0.2", "example"), ("0.3", "test"),
                                 ("0.4", "test"), ("0.5", "test")):
            files = self.files(edition)
            probed, why = oracle.probe_files(files)
            self.assertIsNone(why)
            module = probed["src/app/main.una"]
            self.assertTrue(module.startswith(files["src/app/main.una"]))
            self.assertIn(f"handler {oracle.PROBE_HANDLER}() for Console\n  op print(line) = unit",
                          module)
            self.assertIn(f'{keyword} "{oracle.PROBE_TEST}"\n  given @console = '
                          f"{oracle.PROBE_HANDLER}()\n  do main()\n  expect true\n", module)
            self.assertNotIn("example" if keyword == "test" else "test \"", module)
            # Only the entry module changes.
            self.assertEqual({k: v for k, v in probed.items() if k != "src/app/main.una"},
                             {k: v for k, v in files.items() if k != "src/app/main.una"})
            self.assertEqual(files, self.files(edition))

    def test_a_program_without_an_entry_module_has_no_probe(self):
        files = self.files("0.2")
        self.assertEqual(oracle.probe_files({k: v for k, v in files.items() if k != "una.toml"}),
                         (None, "no manifest"))
        self.assertEqual(oracle.probe_files(package("hunt", "0.2", {"app.main": "module app.main\n"})),
                         (None, "no entry"))
        self.assertEqual(oracle.probe_files(self.files("0.2", entry="app.other")),
                         (None, "no module file for the entry app.other"))

    def test_an_edition_0_4_package_names_its_entry_in_ita_una(self):
        from hunt import packages
        files = packages.package_files("hunt", "0.4", {"app.main": "module app.main\n\n"
                                                        "pub main() -> Unit = unit\n"},
                                       entry="app.main", grants=["console"])
        self.assertIn("ita.una", files)
        self.assertNotIn("una.toml", files)
        self.assertEqual(oracle.manifest_of(files), ("0.4", "app.main"))
        probed, why = oracle.probe_files(files)
        self.assertIsNone(why)
        self.assertIn(f'test "{oracle.PROBE_TEST}"', probed["src/app/main.una"])
        no_run = packages.package_files("hunt", "0.4", {"app.main": "module app.main\n"})
        self.assertEqual(oracle.manifest_of(no_run), ("0.4", None))
        self.assertEqual(oracle.probe_files(no_run), (None, "no entry"))
        # Every program of the gate with a varied literal has a probe, or no `[run] entry`.
        for prog in gate.programs():
            if prog.vary:
                probed, why = oracle.probe_files(prog.files)
                self.assertTrue(probed is not None or why == "no entry", (prog.name, why))

    def doc_of(self, schema="una.test/1", name=None, result=None, trace=None, diagnostics=(),
                 count=1):
        name = oracle.PROBE_TEST if name is None else name
        test = {"module": "app.main", "name": name, "outcome": "pass", "reason": None,
                "result": result or {"kind": "ok", "value": "unit"},
                "trace": [self.NOTE] if trace is None else trace}
        return json.dumps({"schema": schema, "tier": 1, "redacted": False,
                           "diagnostics": list(diagnostics),
                           oracle.PROBE_SCHEMAS[schema]: [test] * count, "passed": 1, "failed": 0})

    def probe(self, answer, files=None):
        """`run_probe` with `sandbox.run` answering `answer(argv, cwd)`; returns the end and the
        argv seen."""
        seen = []
        saved = oracle.sandbox.run, oracle.sandbox.fresh_dir

        def run(argv, cwd, writable, timeout, env_extra=None, mock_port=None):
            seen.append(list(argv))
            return answer(argv, cwd)
        oracle.sandbox.run = run
        try:
            with tempfile.TemporaryDirectory() as tmp:
                oracle.sandbox.fresh_dir = lambda root, prefix: tempfile.mkdtemp(prefix=prefix,
                                                                                  dir=tmp)
                end = oracle.run_probe("una", files or self.files("0.2"), "p", tmp, 1)
        finally:
            oracle.sandbox.run, oracle.sandbox.fresh_dir = saved
        return end, seen

    def test_run_probe_runs_the_probed_package_as_tests_and_reads_the_trace(self):
        written = []

        def answer(argv, cwd):
            with open(os.path.join(cwd, "src", "app", "main.una"), encoding="utf-8") as f:
                written.append(f.read())
            return Run(0, self.doc_of(), "", False, 0.1)
        end, seen = self.probe(answer)
        self.assertEqual(end, ("doc", {"trace": [self.NOTE]}))
        self.assertEqual(len(seen), 1)
        self.assertEqual(seen[0][:4], ["una", "--json", "test", "."])
        for flag in oracle.RUN_LIMITS + native.SOLVER_FLAGS:
            self.assertIn(flag, seen[0])
        self.assertIn(f'example "{oracle.PROBE_TEST}"', written[0])
        # The second schema lists the tests under `tests`; a failed `do` keeps its trace.
        end, _ = self.probe(lambda a, c: Run(0, self.doc_of("una.test/2"), "", False, 0.1))
        self.assertEqual(end, ("doc", {"trace": [self.NOTE]}))
        end, _ = self.probe(lambda a, c: Run(1, self.doc_of(result={"kind": "fail",
                                                                      "variant": "Bad",
                                                                      "value": "Bad"}),
                                             "", False, 0.1))
        self.assertEqual(end, ("doc", {"trace": [self.NOTE]}))

    def test_run_probe_fails_closed(self):
        def end(run):
            return self.probe(lambda a, c: run)[0]
        self.assertEqual(end(Run(1, self.doc_of(diagnostics=[diag("U3014")]), "", False, 0.1)),
                         ("unavailable", "U3014"))
        self.assertEqual(end(Run(1, self.doc_of(diagnostics=[diag("U3014"), diag("U3001")]),
                                 "", False, 0.1)),
                         ("unavailable", "U3001, U3014"))
        self.assertEqual(end(Run(None, "", "", True, 1))[0], "abort")
        self.assertEqual(end(Run(1, self.doc_of(result={"kind": "aborted"}), "", False, 0.1))[0],
                         "abort")
        for run in (Run(1, self.doc_of(diagnostics=[diag("U5002")]), "", False, 0.1),
                    Run(1, self.doc_of(diagnostics=[diag("U5003")]), "", False, 0.1),
                    Run(0, self.doc_of(diagnostics=[diag("U0001", "warning")]), "", False, 0.1),
                    Run(0, "not json", "", False, 0.1),
                    Run(0, run_doc("ok", ["done"]), "", False, 0.1),
                    Run(0, self.doc_of(count=0), "", False, 0.1),
                    Run(0, self.doc_of(count=2), "", False, 0.1),
                    Run(0, self.doc_of(name="other"), "", False, 0.1),
                    Run(0, self.doc_of(result={"kind": "odd"}), "", False, 0.1),
                    Run(3, self.doc_of(), "", False, 0.1)):
            self.assertEqual(end(run)[0], "error", run.stdout[:80])
        # No entry module: unavailable before any run.
        end, seen = self.probe(lambda a, c: Run(0, "", "", False, 0.1),
                               files=package("hunt", "0.2", {"app.main": "module app.main\n"}))
        self.assertEqual(end, ("unavailable", "no entry"))
        self.assertEqual(seen, [])

    def observe(self, probe, table=None, observers=("public", "internal"), probe_observers=None):
        run = Run(0, run_doc("ok", ["done"]), "", False, 0.1)
        return oracle.observe(run, list(observers), table or self.TABLE, "secret", False, probe,
                              probe_observers)

    def test_the_probes_events_join_the_views_by_accepts_and_the_liveness_view_whole(self):
        table = oracle.accepts_table({"modules": [{"path": "app.main", "decls": [
            {"kind": "cap", "name": "Vault", "ops": [{"name": "note", "accepts": "secret"}]}]}]})
        end = self.observe(("doc", {"trace": [self.NOTE]}), table)
        self.assertEqual(end[0], "complete")
        self.assertEqual(end[1]["probe"], "available")
        self.assertEqual(end[1]["views"]["public"]["probe"], [])
        self.assertEqual(end[1]["views"]["internal"]["probe"], [])
        self.assertEqual(end[1]["live"]["probe"],
                         [{k: v for k, v in self.NOTE.items() if k != "seq"}])
        # The run's own views are as without a probe, but for the probe's key.
        plain = oracle.observe(Run(0, run_doc("ok", ["done"]), "", False, 0.1),
                               ["public", "internal"], table, "secret")
        for o in ("public", "internal"):
            self.assertEqual({k: v for k, v in end[1]["views"][o].items() if k != "probe"},
                             plain[1]["views"][o])
        self.assertNotIn("probe", plain[1])
        # Planted as accepting `internal`, the event is in the internal view alone: the canary.
        planted = gate.planted("internal")(table)
        end = self.observe(("doc", {"trace": [self.NOTE]}), planted)
        self.assertEqual(end[1]["views"]["public"]["probe"], [])
        self.assertEqual(end[1]["views"]["internal"]["probe"],
                         [{k: v for k, v in self.NOTE.items() if k not in ("seq", "outcome")}])
        # A view the probe does not join keeps None.
        end = self.observe(("doc", {"trace": [self.NOTE]}), planted, probe_observers=["public"])
        self.assertIsNone(end[1]["views"]["internal"]["probe"])
        self.assertEqual(end[1]["views"]["public"]["probe"], [])

    def test_a_redacted_sink_in_the_probe_is_a_violation(self):
        table = gate.planted("public")({})
        ev = dict(self.NOTE, args={"x": "<redacted:secret>"})
        end = self.observe(("doc", {"trace": [ev]}), table)
        self.assertEqual(end[1]["views"]["public"]["violations"],
                         ["Vault.note(x) is <redacted:secret> at a sink public sees"])
        self.assertEqual(oracle.violations(end),
                         ["Vault.note(x) is <redacted:secret> at a sink internal sees",
                          "Vault.note(x) is <redacted:secret> at a sink public sees"])

    def test_an_unavailable_probe_leaves_none_and_an_erring_one_is_the_ends_error(self):
        end = self.observe(("unavailable", "U3014"))
        self.assertEqual(end[0], "complete")
        self.assertEqual(end[1]["probe"], "unavailable: U3014")
        self.assertIsNone(end[1]["views"]["public"]["probe"])
        self.assertIsNone(end[1]["live"]["probe"])
        self.assertEqual(self.observe(("error", "boom")), ("error", "probe: boom"))
        self.assertEqual(self.observe(("abort", "timeout"))[0], "error")
        # An event of an operation the table does not know is an error, as in a run.
        self.assertEqual(self.observe(("doc", {"trace": [self.NOTE]}))[0], "error")
        # A run that did not complete is judged before the probe.
        run = Run(1, run_doc("aborted", diagnostics=[diag("U6003")]), "", False, 0.1)
        self.assertEqual(oracle.observe(run, ["public"], self.TABLE, "secret", False,
                                        ("error", "boom")), ("error", "probe: boom"))
        self.assertEqual(oracle.observe(run, ["public"], self.TABLE, "secret", False,
                                        ("doc", {"trace": []})), ("abort", ["U6003"]))

    def drive(self, ends, cost=False):
        """`oracle.oracle` on the internal canary with `run_twice_kept` answering `ends`."""
        prog = gate.canary_internal()
        calls = iter(ends)
        probes = []
        saved = oracle.run_twice_kept, oracle.export_core
        oracle.export_core = lambda *a: ({"complete": True, "modules": []}, None)

        def kept(*a):
            probes.append(a[11:13])
            return next(calls), None
        oracle.run_twice_kept = kept
        try:
            buf = io.StringIO()
            with tempfile.TemporaryDirectory() as tmp:
                oracle.oracle([dict(prog.manifest(), digest=prog.digest())], "una", tmp, 1, buf,
                              lambda row: prog, cost=cost)
        finally:
            oracle.run_twice_kept, oracle.export_core = saved
        return json.loads(buf.getvalue()), probes

    def test_the_probe_runs_in_the_plain_mode_alone_and_its_status_is_the_programs(self):
        same = {"public": {"output": ["x"], "probe": []}, "internal": {"output": ["x"], "probe": []}}
        available = ("complete", {"views": same, "live": {}, "probe": "available"})
        row, probes = self.drive([available] * 2)
        self.assertIsNone(row["error"])
        self.assertEqual(row["probe"], "available")
        self.assertEqual(probes, [(True, ["public", "internal"])] * 2)
        row, probes = self.drive([available] * 2, cost=True)
        self.assertEqual(probes, [(False, ["public", "internal"])] * 2)
        unavailable = ("complete", {"views": same, "live": {}, "probe": "unavailable: U3014"})
        row, _ = self.drive([unavailable] * 2)
        self.assertIsNone(row["error"])
        self.assertEqual(row["probe"], "unavailable: U3014")

    def test_a_probe_available_for_the_base_and_not_for_a_variant_is_an_error(self):
        same = {"public": {"output": ["x"]}, "internal": {"output": ["x"]}}
        available = ("complete", {"views": same, "live": {}, "probe": "available"})
        unavailable = ("complete", {"views": same, "live": {}, "probe": "unavailable: U3014"})
        row, _ = self.drive([available, unavailable])
        self.assertIn("the probe is unavailable: U3014 for a variant and available", row["error"])
        self.assertFalse(row["finding"])
        row, _ = self.drive([unavailable, available])
        self.assertIn("for a variant and unavailable: U3014 for the reference", row["error"])
        # A probe's liveness: the liveness view of two complete ends differs by the probe alone.
        live = ("complete", {"views": same, "live": {"probe": [1]}, "probe": "available"})
        other = ("complete", {"views": same, "live": {"probe": [1, 2]}, "probe": "available"})
        row, _ = self.drive([live, other])
        self.assertIsNone(row["error"])
        self.assertTrue(row["live"])
        self.assertFalse(row["finding"])

    def test_the_internal_canary_installs_its_handler_under_a_public_program_counter(self):
        text = gate.canary_internal().files["src/app/main.una"]
        self.assertIn("  guarded(s) with @vault = quiet()\n", text)
        self.assertIn("  if flag\n    work(1)\n  else\n    unit", text)
        self.assertNotIn("work(1) with", text)

    def test_the_live_forms_are_those_the_probe_can_see(self):
        self.assertEqual(set(gate.PINNED_PROBE_UNAVAILABLE), {"U3014"})
        # The two forms pins are set together, from the same measured runs (#2879, card #3003).
        self.assertEqual(gate.LIVE_FORMS is gate.NOT_MEASURED,
                         gate.ORACLE_FORMS is gate.NOT_MEASURED)
        if gate.LIVE_FORMS is gate.NOT_MEASURED:
            # Not measured yet: the gate refuses both (`Gate`), and this test checks the probe's
            # rule on the measured values once they are pinned.
            self.assertIn("LIVE_FORMS", gate.not_measured())
            return
        # The probe cannot see an installation under a public program counter (S-41, #1544).
        self.assertNotIn("H3:install-under-pc", gate.LIVE_FORMS)
        self.assertIn("H3:install-under-pc", gate.ORACLE_FORMS)
        self.assertTrue(set(gate.LIVE_FORMS) <= set(gate.ORACLE_FORMS))
        self.assertEqual(tuple(sorted(gate.LIVE_FORMS)), tuple(gate.LIVE_FORMS))
        self.assertEqual(tuple(sorted(gate.ORACLE_FORMS)), tuple(gate.ORACLE_FORMS))

    @classmethod
    def setUpClass(cls):
        cls.gate_runs = {(p.op, p.seed, p.edition)
                         for p in gate.programs() + gate.retiring_programs()}

    def test_gen_in_the_gates_editions_writes_each_seed_as_the_fixed_run_runs_it(self):
        from hunt.__main__ import cmd_gen
        with tempfile.TemporaryDirectory() as tmp:
            out = io.StringIO()
            saved = sys.stdout
            sys.stdout = out
            try:
                cmd_gen(argparse.Namespace(ops="S2,B1", count=2, seed=767, editions="gate",
                                           out=tmp))
            finally:
                sys.stdout = saved
            with open(os.path.join(tmp, "manifest.jsonl"), encoding="utf-8") as f:
                rows = [json.loads(line) for line in f]
        want = {(op, i, ed) for op in ("S2", "B1") for i in range(2)
                for ed in gate.gate_editions(op, i)}
        got = {(r["op"], i, r["edition"]) for r in rows for i in range(2)
               if r["seed"] == derive_seed(767, r["op"], i)}
        self.assertEqual(got, want)
        self.assertEqual({ed for op, i, ed in want if (op, i) == ("S2", 0)}, {"0.1", "0.2", "0.3"})
        self.assertEqual({ed for op, i, ed in want if (op, i) == ("B1", 0)}, {"0.2", "0.3"})

    def test_the_gates_editions_are_those_of_its_programs(self):
        # `hunt gen --editions gate` is what the Rust suite checks for syntax errors (#1911): its
        # editions are those in which the gate runs a seed, the section of 0.1 and 0.2 included.
        for op in OPERATORS:
            for i in (0, 49, 50):
                seed = derive_seed(767, op, i)
                run = {ed for o, s, ed in self.gate_runs if (o, s) == (op, seed)}
                want = set(gate.gate_editions(op, i)) if i < families.seed_count(op) else set()
                self.assertEqual(run, want, (op, i))


if __name__ == "__main__":
    unittest.main()
