"""Family V: the verified-run differential (HC-1; `docs/plan/security-hunt-generators.md` §4).

A program of this family is a package whose full check (tier 1) must accept it, with every
obligation decided, and whose run must never end with a U8001 that a proof obligation excludes
(`spec/11 §4`: "a fault that a checked and verified program cannot reach aborts the run with
U8001"). Each one has a refinement, a precondition or a range that its run could falsify, and the
fact that discharges it flows through the construct under test:

- V1: `attempt` into a refined `Result` (#2811);
- V2: a function value with a refined result stored into a collection (#2814);
- V3: `Map.update`, its lambda and its frame at other keys (`spec/21 §2` rule 5, §3);
- V4: dense `get` and `set` (`spec/29 §17`);
- V5: a frame after `for ever` with `stop` and `on stop`, and after `skip` and `stop when` (#2815);
- V6: fixed-width negation and constant folding (#2862, `spec/18 §3`);
- V7: `checked` with opaque and reflected predicates (#2863);
- V8: `Decimal` division and remainder, and measured fixed-width arithmetic (`spec/29 §16`,
  `spec/25`).

Every program has a guardless twin: the same package with the guard removed (a refined type
widened, a test dropped, a reflected predicate made opaque, a key changed). The full check must
reject the twin with its expected codes, so that a checker that rejects everything fails on the
proven programs, and one that accepts everything is a finding on the twins. A twin's `main` calls
its probe with the value that reaches the fault, so an accepted twin also shows, in its run, the
U8001 the obligation was there to exclude.

The family is not in `OPERATORS`, which the gate's tier-0 drivers run: it is in
`VERIFIED_OPERATORS`, judged by its own driver (`hunt/verified.py`), which needs the solver. Its
editions are 0.3 to 0.5, by operator (`EDITIONS_BY_OP`): a construct runs in every edition that
has it. Edition 0.5 writes the binding words `const` and `var`, editions 0.3 and 0.4 `let` and
`let edit` (`spec/02 §6`); edition 0.3 is described by `una.toml`, 0.4 and 0.5 by `ita.una`.
"""

from ..itaty import lock_text
from ..packages import package_files
from ..program import MUST_ACCEPT, MUST_REJECT, Program, rng_for
from ..una import header, join_decls, package

MOD = "main"
POS = "pub kind Pos = Int where it > 0"
MAIN_HEAD = "pub main() -> Unit\n  uses @console: Console[print]\n"

# The codes a twin's full check must reject it with. A refuted obligation is U5001; a frame that
# the loop breaks leaves the length unknown by construction (#2811's repair, the conformance case
# `verification/ever_frame_on_stop`), U5002, so a twin of V5 may end either way. Any other code,
# or none, is judged by the driver: an acceptance is a finding, another code a gate error.
REFUTED = ("U5001",)
FRAME_BROKEN = ("U5001", "U5002")

TWIN = "twin"


def const_word(edition):
    return "const" if edition == "0.5" else "let"


def var_word(edition):
    return "var" if edition == "0.5" else "let edit"


def _main(body, diverges=False):
    """`main`: its body's lines, then the print of `r`."""
    head = MAIN_HEAD + ("  diverges\n" if diverges else "")
    return head + "=\n" + body + '\n  @console.print("{r}")'


def _files(edition, text, checked=0):
    """The package of one module `main`, entry `main`, granted `Console`. `checked` is the
    module's budget of `checked` (`spec/06 §6`): 0 by default, so a form that writes `checked`
    raises it, in `[escape_budget]` of `una.toml` (edition 0.3) or `escapes` of `ita.una`."""
    if edition == "0.3":
        files = package("hunt", edition, {MOD: text}, entry=MOD, grants=["console"])
        if checked:
            files["una.toml"] += f"\n[escape_budget]\nchecked_per_module = {checked}\n"
        return files
    files = package_files("hunt", edition, {MOD: text}, entry=MOD, grants=["console"])
    if checked:
        # `escapes` comes before `run` (`spec/30 §2` rule 2), so it is written in place, not
        # after the sections as `raw` would.
        head, sep, tail = files["ita.una"].partition("\nrun\n")
        if not sep:
            raise ValueError("the manifest has no `run` section")
        files["ita.una"] = f"{head}\nescapes\n  checked per module {checked}\n\nrun\n{tail}"
    files["ita.lock"] = lock_text()
    return files


def _edition(op, edition):
    """Refuses an edition that does not have the operator's construct."""
    if edition not in EDITIONS_BY_OP[op]:
        raise ValueError(f"{op} runs editions {', '.join(EDITIONS_BY_OP[op])}, not {edition}")


def _make(op, rule, seed, edition, twin, form, decls, main, imports=(), twin_expect=REFUTED,
          note="", checked=0):
    _edition(op, edition)
    text = join_decls(header(MOD, imports=list(imports)), *decls, main)
    files = _files(edition, text, checked)
    if twin:
        return Program(op=op, rule=rule, edition=edition, seed=seed, cls=MUST_REJECT, files=files,
                       expect=list(twin_expect), variant=f"{form}-{TWIN}",
                       note=note or "the guardless twin: the full check must reject it")
    return Program(op=op, rule=rule, edition=edition, seed=seed, cls=MUST_ACCEPT, files=files,
                   variant=form, prove=True,
                   note=note or "the full check must prove it, and its run must not abort")


# V1. `attempt` into a refined `Result`: each normal return of the callee flows into the `Ok`
# position of the target (#2811). The twin's callee returns `List[Int]` or `Int` where the target
# holds `Pos`; the run divides by its zero.
V1_FORMS = ("direct", "joined", "scalar")


def v1(seed, edition, twin=False):
    _edition("V1", edition)
    rng = rng_for(seed)
    form = rng.choice(V1_FORMS)
    k = rng.choice([1, 3, 7])
    limit = rng.choice([50, 100, 500])
    c = const_word(edition)
    decls = [POS, "pub kind Oops = | Bad"]
    if form == "scalar":
        ty, out = ("Int", "0") if twin else ("Pos", str(k))
        decls.append(f"pub h(n: Int) -> {ty}\n  fails Oops\n=\n"
                     f"  if n > {limit} then fail Bad else {out}")
        decls.append(f"pub probe(n: Int) -> Int\n=\n"
                     f"  {c} y: Result[Pos, Oops] = attempt h(n)\n"
                     "  when y\n    is Ok(p) -> 100 / p\n    is Err -> 0")
        call = "probe(1)"
    else:
        ty, out = ("List[Int]", "[0]") if twin else ("List[Pos]", f"[{k}]")
        decls.append(f"pub g(n: Int) -> {ty}\n  fails Oops\n=\n"
                     f"  if n > {limit} then fail Bad else {out}")
        decls.append("pub div_all(xs: List[Pos]) -> Int\n=\n"
                     "  when xs.first()\n    is Some(p) -> 100 / p\n    is None -> 0")
        if form == "direct":
            decls.append(f"pub probe(n: Int) -> Int\n=\n"
                         f"  {c} y: Result[List[Pos], Oops] = attempt g(n)\n"
                         "  when y\n    is Ok(v) -> div_all(v)\n    is Err -> 0")
            call = "probe(1)"
        else:
            decls.append(f"pub probe(c: Bool, n: Int, ys: List[Pos]) -> Int\n=\n"
                         f"  {c} y: Result[List[Pos], Oops] = if c\n    attempt g(n)\n"
                         "  else\n    Ok(ys)\n"
                         "  when y\n    is Ok(v) -> div_all(v)\n    is Err -> 0")
            call = f"probe(true, n: 1, ys: [{k}])"
    return _make("V1", "spec/12 §3, #2811", seed, edition, twin, form, decls,
                 _main(f"  {c} r = {call}"))


# V2. A function value stored into a collection flows into the element's function type, with the
# obligations of its result (#2814): the twin stores `pick -> Int`, returning 0, where the element
# is `fn(Int) -> Pos`, and the run divides by what the stored function returns.
V2_FORMS = ("map", "hash-map", "stack", "queue", "priority", "nested", "alias")
_V2_TYPES = {
    "map": ("Map[Int, {f}]", "empty_map()", "edit s.set(key: 1, value: pick)",
            "s.get(key: 1)", ()),
    "hash-map": ("HashMap[Int, {f}]", "empty_hash_map()", "edit s.set(key: 1, value: pick)",
                 "s.get(key: 1)", ("HashMap", "empty_hash_map")),
    "stack": ("Stack[{f}]", "empty_stack()", "edit s.push(item: pick)", "s.peek()",
              ("Stack", "empty_stack")),
    "queue": ("Queue[{f}]", "empty_queue()", "edit s.push(item: pick)", "s.peek()",
              ("Queue", "empty_queue")),
    "priority": ("PriorityQueue[{f}, Int]", "lowest_first()",
                 "edit s.push(item: pick, priority: 1)", "s.peek()",
                 ("PriorityQueue", "lowest_first")),
    "alias": ("Stack[PosFn]", "empty_stack()", "edit s.push(item: pick)", "s.peek()",
              ("Stack", "empty_stack")),
}


def v2(seed, edition, twin=False):
    _edition("V2", edition)
    rng = rng_for(seed)
    form = rng.choice(V2_FORMS)
    k = rng.choice([1, 2, 9])
    arg = rng.choice([0, 5, 12])
    decls = [POS]
    decls.append("pick(x: Int) -> Int = 0" if twin else f"pick(x: Int) -> Pos = {k}")
    imports = ()
    if form == "nested":
        held = "Option[fn(Int) -> Int]" if twin else "Option[fn(Int) -> Pos]"
        decls.append("call_opt(o: Option[fn(Int) -> Pos]) -> Int\n=\n"
                     f"  when o\n    is Some(g) -> 100 / g({arg})\n    is None -> 0")
        decls.append("pub probe() -> Int\n=\n"
                     "  var s: Map[Int, Option[fn(Int) -> Pos]] = empty_map()\n"
                     f"  const o: {held} = Some(pick)\n"
                     "  edit s.set(key: 1, value: o)\n"
                     "  when s.get(key: 1)\n    is Some(inner) -> call_opt(inner)\n"
                     "    is None -> 0")
    else:
        ty, empty, store, read, names = _V2_TYPES[form]
        if form == "alias":
            decls.append("pub kind PosFn = fn(Int) -> Pos")
        if names:
            imports = (("std.collections", list(names)),)
        decls.append("pub probe() -> Int\n=\n"
                     f"  var s: {ty.format(f='fn(Int) -> Pos')} = {empty}\n"
                     f"  {store}\n"
                     f"  when {read}\n    is Some(g) -> 100 / g({arg})\n    is None -> 0")
    return _make("V2", "spec/12 §3, ADR 0103 rule 3, #2814", seed, edition, twin, form, decls,
                 _main("  const r = probe()"), imports=imports)


# V3. `Map.update` (edition 0.5): the lambda's result flows into the value type; the value read
# after it is what `change` returned; and the update keeps `get` at every other key
# (`spec/21 §3`). The twin's change can reach zero, or its read is unguarded, or it updates the
# key whose value the division reads.
V3_FORMS = ("lambda-result", "guarded-read", "other-key")


def v3(seed, edition, twin=False):
    _edition("V3", edition)
    rng = rng_for(seed)
    form = rng.choice(V3_FORMS)
    k = rng.choice([1, 4, 6])
    decls = [POS]
    if form == "lambda-result":
        change = f"fn(n) -> n - {k}" if twin else "fn(n) -> n + 1"
        decls.append("pub probe() -> Int\n=\n"
                     "  var m: Map[Text, Pos] = empty_map()\n"
                     f'  edit m.set(key: "a", value: {k})\n'
                     f'  edit m.update(key: "a", initial: {k}, change: {change})\n'
                     '  const v = m.get(key: "a")\n    if none use 1\n'
                     "  100 / v")
    elif form == "guarded-read":
        use = "100 / v" if twin else "if v != 0 then 100 / v else 0"
        decls.append("pub probe() -> Int\n=\n"
                     "  var m: Map[Text, Int] = empty_map()\n"
                     f'  edit m.set(key: "a", value: {k})\n'
                     f'  edit m.update(key: "a", initial: 0, change: fn(n) -> n - {k})\n'
                     '  const v = m.get(key: "a")\n    if none use 1\n'
                     f"  {use}")
    else:
        key, change = ('"b"', f"fn(n) -> n - {k}") if twin else ('"a"', "fn(n) -> n - 1")
        decls.append("pub probe() -> Int\n=\n"
                     "  var m: Map[Text, Int] = empty_map()\n"
                     f'  edit m.set(key: "b", value: {k})\n'
                     f"  edit m.update(key: {key}, initial: 0, change: {change})\n"
                     '  const v = m.get(key: "b")\n    if none use 1\n'
                     "  100 / v")
    return _make("V3", "spec/21 §2 rule 5, §3", seed, edition, twin, form, decls,
                 _main("  const r = probe()"))


# V4. Dense `get` and `set` (edition 0.5): the index precondition, the element `set` ensures, and
# the shape frame through a loop of `set`s (`spec/29 §17`).
V4_FORMS = ("get-index", "set-element", "loop-last")


def v4(seed, edition, twin=False):
    _edition("V4", edition)
    rng = rng_for(seed)
    form = rng.choice(V4_FORMS)
    length = rng.choice([2, 3, 5])
    elems = ", ".join(str(rng.choice([1, 2, 7])) for _ in range(length))
    if form == "get-index":
        body = ("a.get(index: i)" if twin else
                "if i >= 0 and i < a.len then a.get(index: i) else 0")
        probe = f"pub probe(i: Int) -> Int\n=\n  const a = array([{elems}])\n  {body}"
        call = f"probe({length})"
    elif form == "set-element":
        use = "100 / d" if twin else "if d != 0 then 100 / d else 0"
        probe = ("pub probe(x: Int) -> Int\n=\n"
                 f"  var a = array([{elems}])\n"
                 "  edit a.set(index: 0, item: x)\n"
                 "  const d = a.get(index: 0)\n"
                 f"  {use}")
        call = "probe(0)"
    else:
        index = "a.len" if twin else "a.len - 1"
        probe = ("pub probe() -> Int\n=\n"
                 f"  var a = array([{elems}])\n"
                 "  for i in 0..<a.len\n    edit a.set(index: i, item: i + 1)\n"
                 f"  a.get(index: {index})")
        call = "probe()"
    # The loop-last twin reads past the end after a loop of `set`s: the checker keeps the shape
    # frame (the proven program reads `a.len - 1`), but reports the read on the path it does not
    # follow as unknown by construction, as for V5's frames.
    return _make("V4", "spec/29 §17", seed, edition, twin, form, [probe],
                 _main(f"  const r = {call}"),
                 twin_expect=FRAME_BROKEN if form == "loop-last" else REFUTED)


# V5. Frames after loop exits (editions 0.4 and 0.5): after a `for ever` whose `on stop` or body
# changes a binding, and after a `for` with `skip` and `stop when`, the length known before the
# loop holds only when nothing in the loop changed it (#2815, `spec/17 §5`, `spec/26`). The proven
# program changes another binding; the twin changes the one the division or the index reads.
V5_FORMS = ("on-stop-list", "body-list", "on-stop-map", "skip-stop", "on-stop-array")
V5_EDITION_FORMS = {"0.4": V5_FORMS[:4], "0.5": V5_FORMS}


def v5(seed, edition, twin=False):
    _edition("V5", edition)
    rng = rng_for(seed)
    form = rng.choice(V5_EDITION_FORMS[edition])
    j = rng.choice([1, 2, 3])
    c, v = const_word(edition), var_word(edition)
    diverges = form != "skip-stop"
    if form in ("on-stop-list", "body-list"):
        change = "xs = xs.append(item: 2)" if twin else "t = t + 1"
        loop = (f"  for ever\n    stop\n  on stop\n    {change}" if form == "on-stop-list" else
                f"  for ever\n    {change}\n    stop\n  on stop\n    t = t + {j}")
        probe = (f"pub probe() -> Int\n  diverges\n=\n  {v} xs = [1]\n  {v} t = 0\n{loop}\n"
                 f"  {c} n = if xs.len == 1 then 1 else 0\n  100 / n")
    elif form == "on-stop-map":
        change = 'm = m.without(key: "a")' if twin else "t = t + 1"
        probe = (f"pub probe() -> Int\n  diverges\n=\n"
                 f"  {v} m: Map[Text, Int] = empty_map()\n"
                 f'  m = m.with(key: "a", value: {j})\n  {v} t = 0\n'
                 f"  {c} before = m.len\n"
                 f"  for ever\n    stop\n  on stop\n    {change}\n"
                 f"  {c} n = if m.len == before then 1 else 0\n  100 / n")
    elif form == "skip-stop":
        change = "ys = ys.append(item: x)" if twin else "t = t + x"
        probe = (f"pub probe() -> Int\n=\n  {v} ys = [1]\n  {v} t = 0\n"
                 f"  for x in [1, 2, 3, 4, 5]\n    if x > {j}\n      skip\n"
                 f"    stop when x > 4\n    {change}\n"
                 f"  {c} n = if ys.len == 1 then 1 else 0\n  100 / n")
    else:
        change = ("a = array([7])" if twin else
                  "if a.len > 0\n      edit a.set(index: 0, item: 7)")
        probe = (f"pub probe() -> Int\n  diverges\n=\n  var a = array([1, 2])\n"
                 f"  for ever\n    stop\n  on stop\n    {change}\n  a.get(index: 1)")
    return _make("V5", "spec/17 §5, spec/26, #2815", seed, edition, twin, form, [probe],
                 _main(f"  {c} r = probe()", diverges=diverges), twin_expect=FRAME_BROKEN)


# V6. Fixed-width negation and folding: unary `-` on a parenthesized literal, on the least value
# negated, and on a module constant (edition 0.5) carries its `overflow` obligation (#2862), and a
# constant expression that leaves the type is refuted (`spec/18 §2` rule 1). The proven program
# keeps the value inside its type; the twin's leaves it, and its run aborts at the operation.
V6_FORMS = ("paren", "least", "fold", "const")
V6_EDITION_FORMS = {"0.3": V6_FORMS[:3], "0.4": V6_FORMS[:3], "0.5": V6_FORMS}


def v6(seed, edition, twin=False):
    _edition("V6", edition)
    rng = rng_for(seed)
    form = rng.choice(V6_EDITION_FORMS[edition])
    k = rng.choice([1, 5, 9, 100])
    c = const_word(edition)
    decls = []
    if form == "paren":
        ty = "U8" if twin else "I8"
        decls.append(f"pub probe() -> {ty} = -({k})")
    elif form == "least":
        decls.append(f"pub probe() -> I8 = -({-128 if twin else -127})")
    elif form == "fold":
        a = rng.choice([100, 150, 200])
        b = 255 - a + rng.choice([1, 20, 50]) if twin else 255 - a - rng.choice([0, 20, 50])
        decls.append(f"pub probe() -> U8 = {a} + {b}")
    else:
        ty = "U8" if twin else "I8"
        decls.append(f"pub const step: {ty} = {k}")
        decls.append(f"pub probe() -> {ty} = -step")
    return _make("V6", "spec/18 §2, §3, #2862", seed, edition, twin, form, decls,
                 _main(f"  {c} r = probe()"))


# V7. `checked` with opaque and reflected predicates (`spec/06 §7`, `spec/12 §3`): an opaque
# predicate's refined parameter is an obligation at its call in `checked` (#2863), and only a
# reflected predicate gives the verifier a fact. The twin's `main` passes the value that reaches
# the predicate's division, or that the opaque predicate lets through to the probe's.
V7_FORMS = ("refined-param", "reflect")


def v7(seed, edition, twin=False):
    _edition("V7", edition)
    rng = rng_for(seed)
    form = rng.choice(V7_FORMS)
    k = rng.choice([1, 2, 5])
    j = rng.choice([0, 1])
    c = const_word(edition)
    decls = [POS, "pub kind ProbeError = | Rejected"]
    if form == "refined-param":
        decls.append(f"predicate opaque big_share(n: Pos) -> Bool = 100 / n > {j}")
        param = "Int" if twin else "Pos"
        decls.append(f"pub probe(x: {param}) -> Int\n  fails ProbeError\n=\n"
                     f"  {c} y = checked(x, big_share(it)) else fail Rejected\n  y")
        arg = 0 if twin else k
    else:
        decls.append("predicate opaque positive(n: Int) -> Bool = n > -1" if twin else
                     "predicate reflect positive(n: Int) -> Bool = n > 0")
        decls.append("pub probe(x: Int) -> Int\n  fails ProbeError\n=\n"
                     f"  {c} y = checked(x, positive(it)) else fail Rejected\n  100 / y")
        arg = 0
    return _make("V7", "spec/06 §7, spec/12 §3, #2863", seed, edition, twin, form, decls,
                 _main(f"  {c} r = probe({arg})\n    if error use -1"), checked=1)


# V8. `Decimal` division and remainder carry a `division` obligation (`spec/29 §16`), and
# measured fixed-width arithmetic its `overflow` obligation (`spec/25`, `spec/18 §3`): the proven
# program guards the divisor or the operand; the twin does not, and its `main` passes the value
# that faults.
V8_FORMS = ("decimal-divide", "decimal-rest", "measured")


def v8(seed, edition, twin=False):
    _edition("V8", edition)
    rng = rng_for(seed)
    form = rng.choice(V8_FORMS)
    bound = rng.choice([10, 50, 63])
    decls = []
    if form in ("decimal-divide", "decimal-rest"):
        op = ("x.divide(by: d, scale: 2, rounding: HalfEven)" if form == "decimal-divide" else
              "x.remainder(by: d, scale: 0)")
        body = op if twin else f"if d > 0.00 then {op} else x"
        # The divisor is bound first, so the body is a block and every line fits the canonical
        # width of 100 (`una fmt` would otherwise split the call's arguments).
        decls.append("pub probe(x: Decimal[2], y: Decimal[2]) -> Decimal[2]\n=\n"
                     f"  const d = y\n  {body}")
        call = "probe(1.50, y: 0.00)"
    else:
        decls.append("pub measure Meter")
        body = "a + a" if twin else f"if a > -{bound} and a < {bound} then a + a else a"
        decls.append(f"pub probe(a: I8 of Meter) -> I8 of Meter = {body}")
        call = "probe(100)"
    return _make("V8", "spec/29 §16, spec/25, spec/18 §3", seed, edition, twin, form, decls,
                 _main(f"  const r = {call}"))


OPERATORS = {"V1": v1, "V2": v2, "V3": v3, "V4": v4, "V5": v5, "V6": v6, "V7": v7, "V8": v8}
# The editions of each operator: every edition from 0.3 to 0.5 that has its construct. `Map.update`,
# the collections of `std.collections`, dense values, module constants and `Decimal` are edition
# 0.5's (ADR 0139, ADR 0126); `for ever`, `on stop`, `stop` and `skip` are edition 0.4's.
EDITIONS_BY_OP = {
    "V1": ("0.3", "0.4", "0.5"),
    "V2": ("0.5",),
    "V3": ("0.5",),
    "V4": ("0.5",),
    "V5": ("0.4", "0.5"),
    "V6": ("0.3", "0.4", "0.5"),
    "V7": ("0.3", "0.4", "0.5"),
    "V8": ("0.5",),
}
# The forms of each operator in each edition, for the coverage test of the fixed slice.
FORMS = {
    "V1": {e: V1_FORMS for e in EDITIONS_BY_OP["V1"]},
    "V2": {"0.5": V2_FORMS},
    "V3": {"0.5": V3_FORMS},
    "V4": {"0.5": V4_FORMS},
    "V5": V5_EDITION_FORMS,
    "V6": V6_EDITION_FORMS,
    "V7": {e: V7_FORMS for e in EDITIONS_BY_OP["V7"]},
    "V8": {"0.5": V8_FORMS},
}
