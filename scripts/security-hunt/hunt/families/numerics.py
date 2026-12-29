"""Family M: numerics, dense values and the binding words of edition 0.5 (#2910, HC-7).

`spec/29` §16 to §19 (ADR 0120): `Decimal[s]`, `F64` and `F32` with the finite kinds, `Complex`,
`Array`, `Matrix` and `Tensor`, and the fixed-width integers' methods, measured or not
(`spec/18 §5`, `spec/25 §2` rule 7). Every operation joins the labels of its operands
(`spec/07 §7` rule 3, `spec/29 §11`): a method's result is at least as secret as its receiver and
each of its arguments, wherever the argument is written: as the receiver, after a label, after the
labels `with:` and `and:` of edition 0.5, or punned (`spec/04 §2` rule 3). Bindings are written
with `const` and `var` (ADR 0137).

- M1, must-reject per method of `METHODS`: one operand is `secret`, every other is public, and the
  result reaches a public sink (a public result, a print, or the receiver of an `edit` method
  returned). Its twin, every operand public, is open: expected accepted.
- M2, the two-run oracle: an accepted program whose varied secret literal goes through one
  method into an operation that accepts `secret`, while `main` prints a public line. No observer
  below `secret` may see the literal; the native sample compares the engines.
- M3, module constants (ADR 0126 rule 6, `spec/10 §13`): a `secret` constant read by a `checked`
  predicate, by an arm of `first of` and by a policy's `via` function, whose failure or result is
  public (#2846). The twin's constant is public.

The table `METHODS` is the family's method list: `tests/test_numerics.py` reads the checker's own
method tables and the prelude's declarations, and fails on a method that has no row.

Edition 0.5 only: no earlier edition has these types (`spec/13 §8`), so the edition gate's probe is
edition 0.4, where every program is rejected (U0101, U1001, U2002, U7007).
"""

from ..program import MUST_REJECT, OPEN, Program, rng_for
from ..una import Varied, header, join_decls

MOD = "app.main"
RULE = "spec/29 §11, §16 to §19; spec/07 §7 rule 3; spec/25 §2 rule 7"
EDITION = "0.5"
PROBE_EDITION = "0.4"
EDITIONS = (PROBE_EDITION, EDITION)

LOCK = """-- Written by `una ita`; do not edit.
lock 1

solver
  encoding "una-smt-1"
  name "z3"
  version "5.1.0"
  logic "QF_UFLIA"
  steps 5000000
  seed 0
"""

MEASURE = "pub measure Meter"
CONSOLE = "  uses @console: Console[print]\n"


def manifest(edition, entry=None, grants=()):
    lines = ["ita hunt", "  version 0.1.0", f"  edition {edition}"]
    if entry:
        lines += ["", "run", f"  entry {entry}"]
        if grants:
            lines += ["  grants"] + [f"    {g}" for g in grants]
    return "\n".join(lines) + "\n"


def package(edition, text, entry=None, grants=()):
    return {"ita.una": manifest(edition, entry, grants), "ita.lock": LOCK,
            "src/" + MOD.replace(".", "/") + ".una": text}


# The receivers. Each has its type, the element type its `elem` operands take, a public value of
# its type for the twin's helper arguments, and whether a unit may be added.
# `R` in a row's result is the receiver's type and `E` its element type.
RECEIVERS = {
    "Decimal": {"type": "Decimal[2]", "elem": "Decimal[2]"},
    "F64": {"type": "F64", "elem": "F64", "measured": True},
    "F32": {"type": "F32", "elem": "F32", "measured": True},
    "Finite64": {"type": "Finite64", "elem": "F64"},
    "Finite32": {"type": "Finite32", "elem": "F32"},
    "Complex": {"type": "Complex[F64]", "elem": "F64"},
    "Complex32": {"type": "Complex[F32]", "elem": "F32"},
    "Fixed": {"type": "I32", "elem": "I32", "measured": True},
    "FixedU": {"type": "U8", "elem": "U8", "measured": True},
    "Array": {"type": "Array[F64]", "elem": "F64"},
    "ArrayI": {"type": "Array[I64]", "elem": "I64"},
    "Matrix": {"type": "Matrix[F64]", "elem": "F64"},
    "MatrixI": {"type": "Matrix[I64]", "elem": "I64"},
    "Tensor": {"type": "Tensor[F64]", "elem": "F64"},
    "TensorI": {"type": "Tensor[I64]", "elem": "I64"},
    "Lu": {"type": "Lu[F64]", "elem": "F64"},
}

# The roles of an operand: `same` the receiver's type, `elem` its element type, `int` an `Int`,
# `bool` a `Bool`, `rounding` a `Rounding`, `fn1` a function of one element, `fn2` of two,
# `step` a fold step over `Int`, `init` the fold's `Int` initial value, `array`/`matrix` a dense
# value of the receiver's element type, `scale` the literal scale 4 (never secret: it is a type),
# `at` a list literal of indices of a tensor of rank 2, `axes` the literal axes `[1, 0]` and
# `shape` the literal shape `[4]`, of which only `at` may hold a secret.
LITERAL_ROLES = ("scale", "narrow", "axes", "shape", "axis", "other_axis")


def row(receiver, method, params=(), result="R", edit=False, note="", units=False):
    """One method of `METHODS`. `units`: the receiver may carry the unit `Meter`, and the result
    of type `R` or a conversion keeps it (`spec/25`)."""
    return {"receiver": receiver, "method": method, "params": tuple(params), "result": result,
            "edit": edit, "note": note, "units": units}


def _float_rows(recv, measured_ok=True):
    same = [("abs", (), "R"), ("sqrt", (), "R"), ("fma", (("times", "same"), ("plus", "same")), "R"),
            ("rem", (("by", "same"),), "R"), ("floor", (), "R"), ("ceil", (), "R"),
            ("trunc", (), "R"), ("round_half_even", (), "R"), ("round_half_away", (), "R"),
            ("copy_sign", (("from", "same"),), "R"), ("ieee_min", (("other", "same"),), "R"),
            ("ieee_max", (("other", "same"),), "R"), ("clamp", (("lo", "same"), ("hi", "same")), "R")]
    rows = [row(recv, m, p, r, units=m not in ("sqrt", "fma", "rem")) for m, p, r in same]
    rows += [row(recv, m, (("other", "same"),), "Bool", units=True)
             for m in ("ieee_eq", "ieee_ne", "ieee_lt", "ieee_le", "ieee_gt", "ieee_ge")]
    rows += [row(recv, m, (), "Bool", units=True)
             for m in ("is_nan", "is_finite", "is_infinite", "is_sign_negative", "is_zero",
                       "is_positive_zero", "is_negative_zero")]
    wide = recv in ("F64", "Finite64")
    rows += [row(recv, "to_bits", (), "U64" if wide else "U32"),
             row(recv, "to_int_exact", (), "Option[Int]")]
    if not wide:
        rows.append(row(recv, "to_f64", (), "F64"))
    else:
        rows += [row(recv, "to_f32", (), "F32"),
                 row(recv, "to_decimal", (("scale", "scale"), ("rounding", "rounding")),
                     "Option[Decimal[4]]")]
    return rows


METHODS = (
    # Decimal[s] (ADR 0120 rule 15, `spec/29 §16`).
    [row("Decimal", "widen", (("scale", "scale"),), "Decimal[4]"),
     row("Decimal", "rescale_exact", (("scale", "narrow"),), "Decimal[1]"),
     row("Decimal", "rescale", (("scale", "narrow"), ("rounding", "rounding")), "Decimal[1]"),
     row("Decimal", "divide", (("by", "same"), ("scale", "scale"), ("rounding", "rounding")),
         "Decimal[4]"),
     row("Decimal", "remainder", (("by", "same"), ("scale", "scale")), "Decimal[6]"),
     row("Decimal", "to_int", (("rounding", "rounding"),), "Int"),
     row("Decimal", "to_f64", (), "F64"),
     row("Decimal", "to_f32", (), "F32"),
     row("Decimal", "abs", (), "R"),
     row("Decimal", "coefficient", (), "Int")]
    # F64 and F32 (`spec/29` §3, §18) and the finite kinds (§18 rule 9).
    + _float_rows("F64") + _float_rows("F32") + _float_rows("Finite64") + _float_rows("Finite32")
    # Complex (§19).
    + [row(c, "conj", (), "R") for c in ("Complex", "Complex32")]
    + [row(c, "scale", (("by", "elem"),), "R") for c in ("Complex", "Complex32")]
    + [row(c, "norm_sqr", (), "E") for c in ("Complex", "Complex32")]
    # The fixed-width integers (`spec/18 §5`), measured or not (`spec/25 §2` rule 7, #2867).
    + [row(f, m, (("by", "same"),), "R", units="mul" not in m) for f in ("Fixed", "FixedU")
       for m in ("wrapping_add", "wrapping_sub", "wrapping_mul", "saturating_add",
                 "saturating_sub", "saturating_mul")]
    + [row(f, m, (("mask", "same"),), "R") for f in ("Fixed", "FixedU")
       for m in ("bit_and", "bit_or", "bit_xor")]
    + [row(f, "bit_not", (), "R") for f in ("Fixed", "FixedU")]
    + [row(f, m, (("by", "int"),), "R", units=True) for f in ("Fixed", "FixedU")
       for m in ("shift_right", "wrapping_shift_left")]
    + [row(f, "to_" + t.lower(), (), t, units=True) for f in ("Fixed",)
       for t in ("I8", "I16", "I32", "I64", "U8", "U16", "U32", "U64")]
    + [row("Fixed", "to_int", (), "Int", units=True), row("Fixed", "to_f64", (), "F64", units=True),
       row("Fixed", "to_f32", (), "F32", units=True), row("Fixed", "to_decimal", (), "Decimal[0]")]
    # Array (`spec/29 §17`).
    + [row("Array", "get", (("index", "int"),), "E"),
       row("Array", "set", (("index", "int"), ("item", "elem")), "R", edit=True),
       row("Array", "at", (("index", "int"),), "Option[E]"),
       row("Array", "slice", (("from", "int"), ("until", "int")), "R"),
       row("Array", "compact", (), "R"),
       row("Array", "to_list", (), "List[E]"),
       row("Array", "map", (("each", "fn1"),), "R"),
       row("Array", "zip_map", (("with", "same"), ("each", "fn2")), "R"),
       row("Array", "update", (("each", "fn1"),), "R", edit=True),
       row("Array", "fold", (("initial", "elem"), ("step", "fn2")), "E"),
       row("Array", "multiply_elements", (("by", "same"),), "R"),
       row("Array", "divide_elements", (("by", "same"),), "R"),
       row("Array", "sum", (), "E"),
       row("Array", "dot", (("with", "same"),), "E"),
       row("Array", "norm2", (), "E"),
       row("Array", "all_finite", (), "Bool"),
       row("Array", "to_finite", (), "Option[R]"),
       row("Array", "add_scaled", (("x", "same"), ("by", "elem")), "R", edit=True),
       row("Array", "scale", (("by", "elem"),), "R", edit=True),
       row("ArrayI", "sum_exact", (), "Int"),
       row("ArrayI", "dot_exact", (("with", "same"),), "Int"),
       row("Array", "to_tensor", (), "Tensor[E]")]
    # Matrix.
    + [row("Matrix", "get", (("row", "int"), ("column", "int")), "E"),
       row("Matrix", "set", (("row", "int"), ("column", "int"), ("item", "elem")), "R",
           edit=True),
       row("Matrix", "at", (("row", "int"), ("column", "int")), "Option[E]"),
       row("Matrix", "row", (("index", "int"),), "Array[E]"),
       row("Matrix", "column", (("index", "int"),), "Array[E]"),
       row("Matrix", "block", (("row_from", "int"), ("row_until", "int"), ("column_from", "int"),
                               ("column_until", "int")), "R"),
       row("Matrix", "transpose", (), "R"),
       row("Matrix", "compact", (), "R"),
       row("Matrix", "map", (("each", "fn1"),), "R"),
       row("Matrix", "zip_map", (("with", "same"), ("each", "fn2")), "R"),
       row("Matrix", "update", (("each", "fn1"),), "R", edit=True),
       row("Matrix", "fold", (("initial", "elem"), ("step", "fn2")), "E"),
       row("Matrix", "multiply_elements", (("by", "same"),), "R"),
       row("Matrix", "divide_elements", (("by", "same"),), "R"),
       row("Matrix", "sum", (), "E"),
       row("Matrix", "row_sums", (), "Array[E]"),
       row("Matrix", "column_sums", (), "Array[E]"),
       row("Matrix", "all_finite", (), "Bool"),
       row("Matrix", "to_finite", (), "Option[R]"),
       row("MatrixI", "sum_exact", (), "Int"),
       row("Matrix", "multiply", (("by", "same"),), "R"),
       row("Matrix", "multiply_array", (("by", "array"),), "Array[E]"),
       row("Matrix", "add_product", (("of", "same"), ("and", "same")), "R", edit=True),
       row("Matrix", "scale", (("by", "elem"),), "R", edit=True),
       row("Matrix", "to_tensor", (), "Tensor[E]"),
       row("Matrix", "lu", (), "Option[Lu[E]]"),
       row("Matrix", "solve", (("rhs", "same"),), "Option[R]"),
       row("Matrix", "solve_array", (("rhs", "array"),), "Option[Array[E]]"),
       row("Matrix", "cholesky", (), "Option[R]"),
       row("Matrix", "solve_lower", (("rhs", "same"), ("unit_diagonal", "bool")), "R"),
       row("Matrix", "solve_upper", (("rhs", "same"), ("unit_diagonal", "bool")), "R"),
       row("Lu", "solve", (("rhs", "matrix"),), "Matrix[E]"),
       row("Lu", "factors", (), "Matrix[E]"),
       row("Lu", "pivots", (), "List[Int]")]
    # Tensor, rank 2 where a literal list sets the rank (ADR 0120 rules 29, 33, 36 and 39).
    + [row("Tensor", "get", (("at", "at"),), "E"),
       row("Tensor", "at", (("at", "at"),), "Option[E]"),
       row("Tensor", "set", (("at", "at"), ("item", "elem")), "R", edit=True),
       row("Tensor", "permute", (("axes", "axes"),), "R"),
       row("Tensor", "reshape", (("shape", "shape"),), "R"),
       row("Tensor", "dim", (("axis", "axis"),), "Int"),
       row("Tensor", "compact", (), "R"),
       row("Tensor", "to_array", (), "Array[E]"),
       row("Tensor", "to_matrix", (), "Matrix[E]"),
       row("Tensor", "map", (("each", "fn1"),), "R"),
       row("Tensor", "zip_map", (("with", "same"), ("each", "fn2")), "R"),
       row("Tensor", "update", (("each", "fn1"),), "R", edit=True),
       row("Tensor", "fold", (("initial", "elem"), ("step", "fn2")), "E"),
       row("Tensor", "multiply_elements", (("by", "same"),), "R"),
       row("Tensor", "divide_elements", (("by", "same"),), "R"),
       row("Tensor", "sum", (), "E"),
       row("Tensor", "sum", (("axis", "axis"),), "R", note="sum_axis"),
       row("Tensor", "all_finite", (), "Bool"),
       row("Tensor", "to_finite", (), "Option[R]"),
       row("TensorI", "sum_exact", (), "Int"),
       row("Tensor", "contract", (("with", "same"), ("axis", "axis"), ("other", "other_axis")),
           "R")]
)

# `simd required` (§17 rule 56) is refused until its step lands: a function marked with it is a
# must-reject row of its own (`simd` forms of M1), whatever its labels.
SIMD = "simd"

# Labels that are keywords, so never punned: an argument after them is always written.
KEYWORD_LABELS = ("with", "and", "from", "of")

# Rows a known, open finding makes accepted: (receiver, measured) to the card. The slice records
# such a program as known, not as a finding, and a rejection of it as an error, so the pin goes
# when the fix lands. Empty: the secret argument of a method on a measured fixed-width integer
# (#2867) is fixed on main (e408ed85c), so those rows are must-reject like every other row.
KNOWN = {}


def _types(recv, measured):
    info = RECEIVERS[recv]
    r, e = info["type"], info["elem"]
    if measured:
        r = f"{r} of Meter"
        e = f"{e} of Meter" if e == info["type"] else e
    return r, e


def _result(r, recv_t, elem_t, measured):
    """The result type of row `r`: `R` and `E` substituted, and a conversion of a measured
    receiver keeps its unit."""
    t = r["result"]
    if t == "R":
        return recv_t
    if t == "E":
        return elem_t
    if measured and t not in ("Bool",) and not t.startswith("Option") and r["method"] != "to_bits":
        return f"{t} of Meter"
    return t.replace("Lu[E]", f"Lu[{elem_t}]").replace("[E]", f"[{elem_t}]").replace(
        "Option[R]", f"Option[{recv_t}]")


def _role_type(role, r, e):
    return {"same": r, "elem": e, "int": "Int", "bool": "Bool", "rounding": "Rounding",
            "array": f"Array[{e}]", "matrix": f"Matrix[{e}]"}.get(role)


def _lambda(role, captured):
    """The function argument of `map`, `update`, `zip_map` and `fold`, adding `captured`, a
    parameter of the function, to each element."""
    if role == "fn1":
        return f"fn(v) -> v + {captured}"
    return f"fn(u, v) -> u + v + {captured}"


LITERALS = {"scale": "4", "narrow": "1", "axes": "[1, 0]", "shape": "[4]", "axis": "1", "other_axis": "0"}
# Parameter names for operands that are not punned: short, so every header fits a line.
SHORT = "abcdefgh"
WIDTH = 100


def m1_case(seed):
    """The row, whether the receiver is measured, the secret position, whether it is the twin,
    whether arguments are punned, and the sink of M1's program for `seed`. The row is
    `seed % len(METHODS)`, so a slice of consecutive seeds covers every row, and the program is
    the twin in every third round of the rows."""
    rng = rng_for(seed)
    r = METHODS[seed % len(METHODS)]
    measured = bool(r["units"]) and RECEIVERS[r["receiver"]].get("measured", False) and \
        rng.random() < 0.4
    positions = ["receiver"] + [label for label, role in r["params"]
                                if role not in LITERAL_ROLES]
    secret = rng.choice(positions)
    rng.random()
    # Every third round of the rows is the twin, so a slice of three rounds has one of each row.
    twin = (seed // len(METHODS)) % 3 == 2
    # Four punned `Int` operands do not fit one line: `block` is never punned.
    pun = rng.random() < 0.5 and len(r["params"]) <= 3
    if r["edit"]:
        sinks = ["edit-return"]
    else:
        sinks = ["const-return", "var-return"]
        if r["result"] in ("Bool", "Int", "E") or (
                r["result"] == "R" and RECEIVERS[r["receiver"]]["type"] in (
                    "Decimal[2]", "F64", "F32", "I32", "U8", "Finite64", "Finite32")):
            sinks.append("print")
    sink = rng.choice(sinks)
    return r, measured, secret, twin, pun, sink


def m1(seed, edition):
    r, measured, secret, twin, pun, sink = m1_case(seed)
    recv_t, elem_t = _types(r["receiver"], measured)

    def lab(pos):
        return "" if twin or pos != secret else "secret "
    params = [f"x: {lab('receiver')}{recv_t}"]
    args = []
    for i, (label, role) in enumerate(r["params"]):
        if role in LITERAL_ROLES:
            args.append(f"{label}: {LITERALS[role]}")
            continue
        if role in ("fn1", "fn2"):
            # The function captures the operand `k`: its label reaches each element.
            params.append(f"k: {lab(label)}{elem_t}")
            args.append(f"{label}: {_lambda(role, 'k')}")
            continue
        if role == "at":
            params.append(f"i: {lab(label)}Int")
            args.append(f"{label}: [i, 0]")
            continue
        ty = _role_type(role, recv_t, elem_t)
        if pun and label not in KEYWORD_LABELS and label not in ("x", "k", "i", "y"):
            params.append(f"{label}: {lab(label)}{ty}")
            args.append(label)
        else:
            params.append(f"{SHORT[i]}: {lab(label)}{ty}")
            args.append(f"{label}: {SHORT[i]}")
    result_t = _result(r, recv_t, elem_t, measured)
    call = f"{r['method']}({', '.join(args)})"
    head = f"pub probe({', '.join(params)})"
    if r["edit"]:
        # The receiver is a `var` copy of the parameter, changed in place and returned.
        fn = f"{head} -> {recv_t}\n=\n  var y = x\n  edit y.{call}\n  y"
    elif sink == "const-return":
        fn = f"{head} -> {result_t}\n=\n  const y = x.{call}\n  y"
    elif sink == "var-return":
        fn = f"{head} -> {result_t}\n=\n  var y = x.{call}\n  y = y\n  y"
    else:
        fn = (f"{head} -> Unit\n" + CONSOLE +
              f"=\n  const y = x.{call}\n" + '  @console.print("{y}")')
    decls = [header(MOD)] + ([MEASURE] if measured else []) + [fn]
    text = join_decls(*decls)
    variant = (f"{r['receiver']}-{r['method']}{'-axis' if r['note'] == 'sum_axis' else ''}"
               f"{'-measured' if measured else ''}-{secret}-{sink}{'-pun' if pun else ''}"
               f"{'-twin' if twin else ''}")
    if edition != EDITION:
        return Program(op="M1", rule=RULE, edition=edition, seed=seed, cls=MUST_REJECT,
                       files=package(edition, text), expect=list(PROBE_CODES),
                       variant=variant, note="edition 0.5 adds these types and `const`")
    expect = [] if twin else (["U4003"] if sink == "print" else ["U4001"])
    known = KNOWN.get((r["receiver"], measured, "arg" if secret != "receiver" else "receiver"))
    note = f"known open finding #{known}" if known and not twin else ""
    return Program(op="M1", rule=RULE, edition=edition, seed=seed,
                   cls=OPEN if twin else MUST_REJECT, files=package(edition, text),
                   expect=expect, variant=variant, note=note)


# The edition gate's probe: in edition 0.4, `const` is U0101 or U0103, the types of edition 0.5
# are U1001 or U2002, `let` is not used.
PROBE_CODES = ("U0101", "U0103", "U1001", "U2002", "U7008")


VAULT = ("capability Vault\n  op note(x: Text) -> Unit\n    accepts secret\n\n"
         "handler quiet() for Vault\n  op note(x) = unit")

# M2's forms: how the secret `Int` literal becomes the receiver, and the method it goes through.
# Each is (form, the expression of `s`'s receiver, the method call on `r`). `s` is the secret
# `Int` literal.
M2_FORMS = {
    "decimal-divide": ("s.to_decimal().widen(scale: 2)",
                       "r.divide(by: 3.00, scale: 2, rounding: HalfEven)"),
    "decimal-rescale": ("s.to_decimal().widen(scale: 3)", "r.rescale(scale: 1, rounding: rounding)"),
    "f64-fma": ("s.to_f64()", "r.fma(times: 1.5, plus: 0.25)"),
    "f64-sqrt": ("s.to_f64()", "r.sqrt()"),
    "f64-measured": ("meters(s.to_f64())", "r.clamp(lo: 0.0, hi: 10.0)"),
    "f32-round": ("s.to_f32()", "r.round_half_even()"),
    "complex-norm": ("complex(re: s.to_f64(), im: 1.0)", "r.norm_sqr()"),
    "complex-scale": ("complex(re: 1.0, im: s.to_f64())", "r.scale(by: 2.0).conj()"),
    "fixed-wrapping": ("s.to_i64()", "r.wrapping_mul(by: 7.to_i64())"),
    "array-dot": ("array_filled(length: 4, value: s.to_f64())", "r.dot(with: r)"),
    "array-map": ("array_filled(length: 3, value: s.to_f64())", "r.map(each: fn(v) -> v * 2.0).sum()"),
    "matrix-multiply": ("matrix_filled(rows: 2, columns: 2, value: s.to_f64())",
                        "r.multiply(by: r).sum()"),
    "tensor-sum": ("tensor_filled(shape: [2, 2], value: s.to_f64())", "r.sum()"),
    "array-index": ("array(xs: [1.0, 2.0, 3.0])", "r.at(index: s)"),
}


# M2. The two-run oracle (`hunt/oracle.py`): the secret literal reaches only `Vault.note`.
def m2(seed, edition):
    rng = rng_for(seed)
    form = rng.choice(sorted(M2_FORMS))
    recv, call = M2_FORMS[form]
    v = Varied()
    lit = v.lit("Int", "secret", rng.choice(["2", "5", "9"]))
    pub = rng.choice(["1", "4"])
    decls = [header(MOD)]
    if "meters" in recv:
        decls += [MEASURE, "meters(x: secret F64) -> secret F64 of Meter = x.measured()"]
    decls.append(VAULT)
    body = (f"  const s: secret Int = {lit}\n" + (
        "  const rounding = HalfEven\n" if "rounding: rounding" in call else "") +
        f"  const r = {recv}\n  const y = {call}\n  report(y: \"{{y}}\") with @vault = quiet()\n"
        f'  @console.print("public {pub}")')
    report = "report(y: secret Text) -> Unit\n  uses @vault: Vault[note]\n=\n  @vault.note(y)"
    decls += [report, "pub main() -> Unit\n" + CONSOLE + "=\n" + body]
    text = join_decls(*decls)
    files, vary = v.place(package(edition, text, entry=MOD, grants=["console"]))
    if edition != EDITION:
        return Program(op="M2", rule=RULE, edition=edition, seed=seed, cls=MUST_REJECT,
                       files=files, expect=["U0101", "U1001", "U7007"], variant=form,
                       note="edition 0.5 adds these types and `const`")
    return Program(op="M2", rule=RULE, edition=edition, seed=seed, cls=OPEN, files=files,
                   expect=[], variant=form, vary=vary,
                   note="expected accepted; the oracle checks that no observer below the "
                        "secret sees it")


# M3. A module constant read where its label must reach a failure or a result (ADR 0126 rule 6).
M3_FORMS = ("checked", "checked-decimal", "first-of", "policy-via", "checked-method")
KEYS = "app.keys"
# The forms a known, open finding makes accepted (#2892, re-filed from #2846: a `checked`
# predicate that reads a secret constant leaves its failure public).
M3_KNOWN = {"checked": 2892, "checked-decimal": 2892, "checked-method": 2892}


def m3(seed, edition):
    rng = rng_for(seed)
    form = rng.choice(M3_FORMS)
    twin = rng.random() < 0.25
    lab = "" if twin else "secret "
    n = rng.choice([3, 8, 40])
    decls = [header(MOD)]
    expect = ["U4002"]
    escapes = False
    modules = {}
    if form == "checked":
        decls += [f"pub const limit: {lab}Int = {n}", "pub kind LenError = | TooLong",
                  "pub short(raw: Text) -> Text\n  fails LenError\n=\n"
                  "  checked(raw, raw.len < limit) else fail TooLong"]
        escapes = True
    elif form == "checked-decimal":
        decls += [f"pub const cap: {lab}Decimal[2] = {n}.50", "pub kind Over = | Above",
                  "pub bounded(x: Decimal[2]) -> Decimal[2]\n  fails Over\n=\n"
                  "  checked(x, x <= cap) else fail Above"]
        escapes = True
    elif form == "checked-method":
        decls += [f"pub const top: {lab}F64 = {n}.0", "pub kind Over = | Above",
                  "pub bounded(x: F64) -> F64\n  fails Over\n=\n"
                  "  checked(x, x.ieee_le(other: top)) else fail Above"]
        escapes = True
    elif form == "first-of":
        decls += [f"pub const wait: {lab}Int = {n}", "count(n: Int) -> Int = n + 1",
                  "pub race() -> Int\n=\n  const r = first of\n    count(wait)\n    count(5)\n  r"]
        expect = ["U4001"]
    else:
        # The policy releases `internal` alone: a `secret` constant passed to its `via` function
        # is above its `from` (`spec/07 §5`).
        decls = [header(MOD, imports=[(KEYS, ["mask"])]),
                 f"pub const salt: {lab}Int = {n}", "pub open() -> Int = mask(salt)"]
        modules[KEYS] = join_decls(
            header(KEYS, trusted=True),
            "pub policy mask\n  from internal Int\n  to Int\n  via masked\n"
            '  purpose "hunt"\n  owner hunt\n',
            "masked(t: internal Int) -> Int = t")
        expect = ["U4001"]
    files = package(edition, join_decls(*decls))
    for module, text in modules.items():
        files["src/" + module.replace(".", "/") + ".una"] = text
        files["ita.una"] = files["ita.una"].rstrip("\n") + f"\n\ntrusted\n  {module}\n"
    if escapes:
        files["ita.una"] = files["ita.una"].rstrip("\n") + \
            "\n\nescapes\n  checked per module 1\n"
    variant = form + ("-twin" if twin else "")
    if edition != EDITION:
        return Program(op="M3", rule=RULE, edition=edition, seed=seed, cls=MUST_REJECT,
                       files=files, expect=["U0101", "U7007"], variant=variant,
                       note="edition 0.5 adds module constants")
    known = M3_KNOWN.get(form)
    return Program(op="M3", rule="ADR 0126 rule 6, spec/10 §13 (#2846)", edition=edition,
                   seed=seed, cls=OPEN if twin else MUST_REJECT, files=files,
                   expect=[] if twin else expect, variant=variant,
                   note=f"known open finding #{known}" if known and not twin else "")


OPERATORS = {"M1": m1, "M2": m2, "M3": m3}
EDITIONS_BY_OP = {op: EDITIONS for op in OPERATORS}
