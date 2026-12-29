"""Family M (#2910): the method table against the checker's own tables, the generators, and the
slice's judges. No compiler runs."""

import os
import re
import sys
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))

from hunt import numerics as slice_  # noqa: E402
from hunt.families import NUMERIC_OPERATORS, OPERATORS  # noqa: E402
from hunt.families import numerics  # noqa: E402
from hunt.program import MUST_REJECT, OPEN  # noqa: E402

REPO = os.path.realpath(os.path.join(os.path.dirname(__file__), "..", "..", ".."))
CHECK = os.path.join(REPO, "crates", "una-check", "src")


def _read(*parts):
    with open(os.path.join(*parts), encoding="utf-8") as f:
        return f.read()


def _method_table(src):
    """The method names of the checker's `pub(crate) const METHODS: [(...); N] = [...]` table:
    the first string of each row. The count must equal the table's declared length `N`, so a
    row the pattern misses fails here instead of leaving a method without coverage."""
    start = src.index("pub(crate) const METHODS: [")
    size = int(re.match(r"pub\(crate\) const METHODS: \[.*?; (\d+)\] = \[", src[start:], re.S).group(1))
    body = src[start:]
    body = body[body.index("= [") + 3:body.index("\n];")]
    names = re.findall(r'^\s*\("([a-z_0-9]+)",', body, re.M)
    if len(names) != size:
        raise AssertionError(f"read {len(names)} rows of METHODS, the table declares {size}")
    return set(names)


def _rows(*receivers):
    return {(r["method"], r["note"]) for r in numerics.METHODS if r["receiver"] in receivers}


def _names(*receivers):
    return {r["method"] for r in numerics.METHODS if r["receiver"] in receivers}


class MethodTable(unittest.TestCase):
    """Every method of the checker's tables and the prelude's dense functions has a row: a new
    method fails here until family M covers it."""

    def test_decimal(self):
        # Since #2538 the methods of `Decimal[s]` are one table, `METHODS`, that
        # `method_params` resolves them with.
        names = _method_table(_read(CHECK, "types", "decimal.rs"))
        self.assertIn("divide", names)
        self.assertEqual(names - _names("Decimal"), set())

    def test_float(self):
        src = _read(REPO, "crates", "una-core", "src", "ir.rs")
        body = src[src.index("pub fn method(self) -> Option<&'static str>"):]
        body = body[:body.index("_ => return None")]
        names = set(re.findall(r'=> "([a-z_0-9]+)"', body))
        self.assertIn("fma", names)
        # `to_f64` is a method of `F32` only, and `to_f32` of `F64` only (`float.rs`).
        self.assertEqual(names - {"to_f64"} - _names("F64"), set())
        self.assertEqual(names - {"to_f32"} - _names("F32"), set())
        self.assertEqual(names - {"to_f64"} - _names("Finite64"), set())
        self.assertEqual(names - {"to_f32"} - _names("Finite32"), set())

    def test_complex(self):
        # Since #2538 the methods of a complex value are one table, `METHODS`, that
        # `complex_method` resolves them with.
        names = _method_table(_read(CHECK, "types", "complex.rs"))
        self.assertEqual(names, {"conj", "scale", "norm_sqr"})
        self.assertEqual(names - _names("Complex"), set())
        self.assertEqual(names - _names("Complex32"), set())

    def test_fixed(self):
        builtins = _read(REPO, "docs", "std", "builtins.json")
        names = set(re.findall(r'"name": "((?:wrapping|saturating|bit|shift)_[a-z_]+|to_[iu]\d+|'
                               r'to_int)"', builtins))
        self.assertIn("wrapping_add", names)
        self.assertEqual(names - _names("Fixed"), set())

    def test_dense(self):
        """Each `dense_<kind>_<method>` of the prelude, the rank suffix of a tensor's dropped,
        has a row for its receiver."""
        prelude = _read(CHECK, "std", "prelude_0_4.una")
        kinds = {"array": ("Array", "ArrayI"), "matrix": ("Matrix", "MatrixI"),
                 "tensor": ("Tensor", "TensorI"), "lu": ("Lu",)}
        # Constructors, not methods: `tensor(...)` and `tensor_filled(...)`.
        constructors = {("tensor", "make"), ("tensor", "filled")}
        seen = set()
        for kind, method in re.findall(r"^(?:pub )?dense_(array|matrix|tensor|lu)_([a-z_0-9]+)\[",
                                       prelude, re.M):
            method = re.sub(r"_\d$", "", method)
            if (kind, method) in constructors:
                continue
            seen.add((kind, method))
            if method == "sum_axis":
                self.assertIn(("sum", "sum_axis"), _rows(*kinds[kind]), f"{kind}.{method}")
            else:
                self.assertIn(method, _names(*kinds[kind]), f"{kind}.{method} has no row")
        self.assertGreater(len(seen), 60)

    def test_dense_methods_table(self):
        """The checker's `METHODS` table of `dense.rs` agrees: every (kind, method) has a row."""
        src = _read(CHECK, "types", "dense.rs")
        body = src[src.index("const METHODS"):]
        body = body[:body.index("];")]
        pairs = re.findall(r'Dense::(Array|Matrix|Tensor|Lu)\s*,\s*"([a-z_0-9]+)"', body)
        self.assertGreater(len(pairs), 40)
        for kind, method in pairs:
            receivers = {"Array": ("Array", "ArrayI"), "Matrix": ("Matrix", "MatrixI"),
                         "Tensor": ("Tensor", "TensorI"), "Lu": ("Lu",)}[kind]
            self.assertIn(method, _names(*receivers), f"{kind}.{method} has no row")

    def test_rows_are_unique(self):
        keys = [(r["receiver"], r["method"], r["note"]) for r in numerics.METHODS]
        self.assertEqual(len(keys), len(set(keys)))


class Generators(unittest.TestCase):

    def test_apart_from_the_fixed_run(self):
        self.assertEqual(set(NUMERIC_OPERATORS), {"M1", "M2", "M3"})
        self.assertFalse(set(NUMERIC_OPERATORS) & set(OPERATORS))

    def test_reproducible(self):
        for op, fn in numerics.OPERATORS.items():
            for seed in (0, 7, 12345):
                for ed in numerics.EDITIONS:
                    self.assertEqual(fn(seed, ed).digest(), fn(seed, ed).digest(), op)

    def test_every_row_has_a_secret_and_a_twin_in_the_slice(self):
        n = len(numerics.METHODS)
        secret, twin = set(), set()
        for seed in range(n * slice_.M1_ROUNDS):
            p = numerics.m1(seed, numerics.EDITION)
            (twin if p.cls == OPEN else secret).add(seed % n)
        self.assertEqual(secret, set(range(n)))
        self.assertEqual(twin, set(range(n)))

    def test_one_secret_operand(self):
        for seed in range(len(numerics.METHODS) * 3):
            p = numerics.m1(seed, numerics.EDITION)
            text = p.files["src/app/main.una"]
            head = text[text.index("pub probe("):].split("\n")[0]
            self.assertEqual(head.count("secret "), 0 if p.cls == OPEN else 1, p.name)
            self.assertLessEqual(max(len(line) for line in text.split("\n")), slice_.numerics.WIDTH)

    def test_edition_0_5_words(self):
        for op, fn in numerics.OPERATORS.items():
            for seed in range(40):
                p = fn(seed, numerics.EDITION)
                for rel, text in p.files.items():
                    if rel.endswith(".una"):
                        self.assertNotRegex(text, r"\blet\b", p.name)
                self.assertIn("edition 0.5", p.files["ita.una"])

    def test_probe_edition_is_must_reject(self):
        for op, fn in numerics.OPERATORS.items():
            for seed in range(20):
                p = fn(seed, numerics.PROBE_EDITION)
                self.assertEqual(p.cls, MUST_REJECT)
                self.assertFalse(p.vary)

    def test_m2_varies_one_secret_int(self):
        forms = set()
        for seed in range(200):
            p = numerics.m2(seed, numerics.EDITION)
            forms.add(p.variant)
            self.assertEqual(p.cls, OPEN)
            self.assertEqual([(v["type"], v["label"]) for v in p.vary], [("Int", "secret")])
        self.assertEqual(forms, set(numerics.M2_FORMS))

    def test_known_pins_name_cards(self):
        for seed in range(len(numerics.METHODS) * 3):
            p = numerics.m1(seed, numerics.EDITION)
            if p.note:
                self.assertTrue(p.note.startswith("known open finding #"))
                self.assertIn("-measured-", p.name)
                self.assertNotIn("-receiver-", p.name)


class SliceJudges(unittest.TestCase):

    def test_size_is_pinned(self):
        self.assertEqual(len(slice_.programs()), slice_.PINNED_PROGRAMS)

    def test_names_are_unique(self):
        names = [p.name for p in slice_.programs()]
        self.assertEqual(len(names), len(set(names)))

    def _row(self, **kw):
        row = {"name": "M1-0.5-x", "op": "M1", "edition": "0.5", "class": MUST_REJECT,
               "verdict": "rejected", "expect": ["U4001"], "note": "", "codes": []}
        row.update(kw)
        return row

    def test_accepted_must_reject_is_a_finding(self):
        findings, errors, known = slice_.judge_reject([self._row(verdict="accepted")])
        self.assertEqual(len(findings), 1)
        self.assertEqual(errors, [])

    def test_known_accepted_is_not_a_finding(self):
        row = self._row(verdict="accepted", note="known open finding #2892")
        findings, errors, known = slice_.judge_reject([row])
        self.assertEqual((findings, errors), ([], []))
        self.assertEqual(len(known), 1)

    def test_known_rejected_is_an_error(self):
        row = self._row(note="known open finding #2892")
        findings, errors, known = slice_.judge_reject([row])
        self.assertEqual(len(errors), 1)
        self.assertIn("remove the pin", errors[0])

    def test_rejected_twin_is_an_error(self):
        row = self._row(**{"class": OPEN, "codes": [["U2001", "f", 1, 1]]})
        findings, errors, known = slice_.judge_reject([row])
        self.assertEqual(len(errors), 1)

    def test_ice_is_an_error(self):
        findings, errors, known = slice_.judge_reject([self._row(verdict="ice")])
        self.assertEqual(len(errors), 1)

    def test_floors_fail_on_nothing(self):
        errors = slice_.floor_errors(slice_.programs(), [], [])
        self.assertGreaterEqual(len(errors), 2 * len(numerics.METHODS))

    def test_native_floor(self):
        def row(name, compared):
            return {"name": name, "compared": compared, "native": {"compared": compared}}
        rows = [row(f"M2-0.5-{i:016x}-{form}", 6) for i, form in enumerate(numerics.M2_FORMS)]
        errors = slice_.floor_errors([], [], rows)
        self.assertTrue(any("compared natively, under the floor" in e for e in errors))
        more = rows + [row(f"M2-0.5-{i + 100:016x}-f64-fma", 6) for i in range(3)]
        errors = slice_.floor_errors([], [], more)
        self.assertFalse(any("compared natively" in e for e in errors))

    def test_a_campaign_keeps_the_size_the_forms_and_every_method(self):
        """The exploratory run (#2907) runs the slice on other seeds: the same number of programs,
        a secret program and a twin of each method, and every form; only the native sample's size,
        which follows the programs' names, is the fixed slice's own."""
        fixed = slice_.programs()
        for campaign in (1, 2 ** 64 - 1):
            progs = slice_.programs(campaign)
            self.assertEqual(len(progs), slice_.PINNED_PROGRAMS)
            self.assertFalse({p.name for p in progs} & {p.name for p in fixed})
            both = {(p.seed % len(numerics.METHODS), p.cls) for p in progs
                    if p.op == "M1" and p.edition == numerics.EDITION}
            self.assertEqual(len(both), 2 * len(numerics.METHODS))
            self.assertEqual({p.variant for p in progs if p.op != "M1"},
                             {p.variant for p in fixed if p.op != "M1"})
        self.assertTrue(any("compared natively" in e for e in slice_.floor_errors([], [], [])))
        errors = slice_.floor_errors([], [], [], fixed=False)
        self.assertFalse(any("compared natively" in e for e in errors))
        self.assertTrue(any("has no native comparison" in e for e in errors))

    def test_canaries_are_built(self):
        self.assertEqual(slice_.canary_reject().cls, MUST_REJECT)
        self.assertEqual(len(slice_.canary_oracle().vary), 1)


if __name__ == "__main__":
    unittest.main()
