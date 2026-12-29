"""Tests of family L and its run (`hunt loops`, #2908) that need no compiler.

    cd scripts/security-hunt && python3 -m unittest discover -s tests
"""

import os
import re
import sys
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))

from hunt import drivers, longrun  # noqa: E402
from hunt.families import LOOP_OPERATORS, OPERATORS  # noqa: E402
from hunt.families import loops as family  # noqa: E402
from hunt.program import MUST_ACCEPT, MUST_REJECT, OPEN, derive_seed  # noqa: E402


PROGS = []


def programs():
    """The run's programs, built once for every test."""
    if not PROGS:
        PROGS.extend(longrun.programs())
    return PROGS


def verdict(kind, *codes):
    return drivers.Verdict(kind, [[c, "src/main.una", 1, 1] for c in codes], 0.1)


class Family(unittest.TestCase):
    def test_kept_apart_from_the_gate(self):
        self.assertFalse(set(LOOP_OPERATORS) & set(OPERATORS))
        self.assertEqual(sorted(LOOP_OPERATORS), ["L1", "L2", "L3", "L4", "L5"])

    def test_every_form_in_the_run(self):
        progs = programs()
        self.assertEqual(longrun.coverage_errors(progs), [])
        self.assertEqual(len({p.name for p in progs}), len(progs))

    def test_rebuilt_from_operator_seed_and_edition(self):
        for p in programs()[::7]:
            again = drivers._build.__wrapped__(p.op, p.seed, p.edition)
            self.assertEqual(again.digest(), p.digest())

    def test_binding_words_of_each_edition(self):
        for p in programs():
            text = "\n".join(t for r, t in p.files.items() if r.endswith(".una")
                             and r.startswith("src/"))
            if p.edition == "0.4":
                self.assertNotRegex(text, r"(?m)^\s*(const|var) ", p.name)
            else:
                self.assertNotRegex(text, r"(?m)^\s*let ", p.name)
            self.assertIn(f"edition {p.edition}", p.files["ita.una"])

    def test_classes_and_twins(self):
        for p in programs():
            if p.op in ("L1", "L2"):
                self.assertEqual(p.cls, MUST_REJECT if p.expect else MUST_ACCEPT, p.name)
            if p.op == "L3":
                self.assertEqual(p.cls, OPEN)
                self.assertEqual(len(p.vary), 1)
                self.assertEqual(p.vary[0]["label"], "secret")
            if p.op == "L5":
                self.assertEqual(p.command, "verify")
        for forms in family.FORMS.values():
            self.assertTrue(any(forms.values()) and not all(forms.values()))

    def test_sites_point_at_their_calls(self):
        for p in programs():
            if p.op != "L4":
                self.assertEqual(p.sites, {})
                continue
            lines = p.files["src/app/main.una"].split("\n")
            for rel, line, col, where in p.sites["policy_calls"]:
                self.assertTrue(lines[line - 1][col - 1:].startswith("reveal("))
                self.assertIn(where, family.L4_SITES)
            for rel, line, col, where in p.sites["checked"]:
                self.assertTrue(lines[line - 1][col - 1:].startswith("checked("))
            self.assertEqual(bool(p.sites["checked"]),
                             "checked per module 1" in p.files["ita.una"])

    def test_names_have_no_path_separator(self):
        for p in programs():
            self.assertNotIn("/", p.name)

    def test_only_its_editions(self):
        with self.assertRaises(ValueError):
            family.l1(derive_seed(1, "L1", 0), "0.3")


def l4_with(position):
    for i in range(2000):
        p = family.l4(derive_seed(5, "L4", i), "0.5")
        if [s[3] for s in p.sites["policy_calls"]] == [position] and not p.sites["checked"]:
            return p
    raise AssertionError(position)


def report_of(prog, sites, checked=0):
    return {"information": {"policy_calls": [
        {"policy": "app.keys.reveal", "site": {"file": f, "start": {"line": ln, "col": c}}}
        for f, ln, c in sites]},
        "escapes": {"checked": [{"module": "app.main", "count": checked, "budget": 1}]
                    if checked else []}}


class Judges(unittest.TestCase):
    def test_reject(self):
        closed = family.l2(derive_seed(1, "L2", 0), "0.5")
        closed.cls, closed.expect = MUST_REJECT, ["U3027"]
        self.assertEqual(longrun.judge_reject(closed, verdict("accepted"))[0], "finding")
        self.assertEqual(longrun.judge_reject(closed, verdict("rejected", "U3027"))[0], "ok")
        self.assertEqual(longrun.judge_reject(closed, verdict("rejected", "U1001"))[0], "error")
        self.assertEqual(longrun.judge_reject(closed, verdict("ice"))[0], "error")
        closed.cls, closed.expect = MUST_ACCEPT, []
        self.assertEqual(longrun.judge_reject(closed, verdict("accepted"))[0], "ok")
        self.assertEqual(longrun.judge_reject(closed, verdict("rejected", "U2017"))[0], "error")

    def test_accounting_sees_a_missing_an_extra_and_an_uncounted_site(self):
        p = l4_with("on-stop")
        site = p.sites["policy_calls"][0]
        self.assertEqual(longrun.judge_sites(p, report_of(p, [site[:3]])), ([], [], []))
        missing, extra, _ = longrun.judge_sites(p, report_of(p, []))
        self.assertEqual(missing, [site])
        _, extra, _ = longrun.judge_sites(p, report_of(p, [site[:3], site[:3]]))
        self.assertEqual(extra, [site[:3]])
        _, extra, _ = longrun.judge_sites(p, report_of(p, [site[:3], ["src/app/main.una", 1, 1]]))
        self.assertEqual(extra, [["src/app/main.una", 1, 1]])
        for i in range(2000):
            q = family.l4(derive_seed(6, "L4", i), "0.5")
            if q.sites["checked"]:
                break
        listed = [s[:3] for s in q.sites["policy_calls"]]
        self.assertEqual(longrun.judge_sites(q, report_of(q, listed, 1)), ([], [], []))
        self.assertTrue(longrun.judge_sites(q, report_of(q, listed, 0))[2])

    def test_known_findings_by_form_and_position(self):
        self.assertEqual(longrun.KNOWN, {})  # each is fixed; the mechanism stays
        self.assertIsNone(longrun.known_of({"op": "L1", "variant": "skip-taken-for"}))
        pins = {("L1", "skip-taken"): "#2893", ("L2", "on-stop-start"): "#2894",
                ("L4", "on-stop"): "#2906", ("L4", "checked until-cond"): "#2906"}
        longrun.KNOWN.update(pins)
        self.addCleanup(longrun.KNOWN.clear)
        self.assertEqual(longrun.known_of({"op": "L1", "variant": "skip-taken-for"}), "#2893")
        self.assertIsNone(longrun.known_of({"op": "L1", "variant": "end-taken-for"}))
        self.assertEqual(longrun.known_of({"op": "L2", "variant": "on-stop-start"}), "#2894")
        self.assertIsNone(longrun.known_of({"op": "L2", "variant": "lambda"}))
        on_stop = {"op": "L4", "missing": [["f", 1, 1, "on-stop"]], "extra": [], "uncounted": []}
        self.assertEqual(longrun.known_of(on_stop), "#2906")
        body = {"op": "L4", "missing": [["f", 1, 1, "body"]], "extra": [], "uncounted": []}
        self.assertIsNone(longrun.known_of(body))
        extra = {"op": "L4", "missing": [], "extra": [["f", 1, 1]], "uncounted": []}
        self.assertIsNone(longrun.known_of(extra))
        cond = {"op": "L4", "missing": [], "extra": [], "uncounted": ["until-cond", "body"]}
        self.assertEqual(longrun.known_of(cond), "#2906")

    def test_verified(self):
        p = family.l5(derive_seed(1, "L5", 0), "0.5")
        p.cls = MUST_REJECT
        self.assertEqual(longrun.judge_verified(p, verdict("accepted"), None)[0], "finding")
        self.assertEqual(longrun.judge_verified(p, verdict("rejected", "U5002"), None)[0], "ok")
        self.assertEqual(longrun.judge_verified(p, verdict("rejected", "U2004"), None)[0], "error")
        p.cls = MUST_ACCEPT
        clean = {"code": 0, "timed_out": False, "u8001": False}
        self.assertEqual(longrun.judge_verified(p, verdict("accepted"), clean)[0], "ok")
        self.assertEqual(longrun.judge_verified(p, verdict("accepted"), dict(clean, u8001=True))[0],
                         "finding")
        self.assertEqual(longrun.judge_verified(p, verdict("rejected", "U5002"), None)[0], "error")

    def test_canaries_build(self):
        self.assertEqual(longrun.canary_reject().cls, MUST_REJECT)
        self.assertEqual(longrun.canary_verify().variant, "until-div-guarded")
        p = longrun.canary_accounting()
        doc = longrun.drop_first_site(report_of(p, [s[:3] for s in p.sites["policy_calls"]]))
        self.assertTrue(longrun.judge_sites(p, doc)[0])
        self.assertEqual(len(longrun.canary_oracle().vary), 1)
        self.assertEqual(longrun.canary_errors({"canary-reject": {"finding": False}}),
                         ["canary-reject: not caught (finding False, error None)"])

    def test_every_known_pin_names_a_form(self):
        for (op, form), card in longrun.KNOWN.items():
            self.assertRegex(card, r"^#\d+$")
            if op == "L4":
                self.assertIn(re.sub(r"^checked ", "", form), family.L4_SITES)
            else:
                self.assertIn(form, family.FORMS[op])
                self.assertTrue(family.FORMS[op][form], f"{form} is a twin")


if __name__ == "__main__":
    unittest.main()
