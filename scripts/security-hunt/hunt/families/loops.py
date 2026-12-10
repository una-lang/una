"""Family L: long-running loop forms (`spec/26`, ADR 0116; Owner decisions 76 and 77, #2908).

`for ever`, `on stop`, `stop`, `skip`, `for until c decreases m` and `diverges`, crossed with
ownership (`take`), labels, policies and `checked` in each block, and `start` in `on stop`, in
editions 0.5 and 0.4 (`const`/`var` there, `let`/`let edit` here). Each form has a twin: a form a
correct checker refuses, with its expected code, and the nearest form it accepts.

- **L1** (`spec/17 §3` rule 3, `spec/26 §3` rule 2, §5 rule 4): a binding taken in a loop body
  stays taken on the path a `skip` or a `stop` leads to, and `on stop` sees the state where the
  loop ended, a host stop before the first iteration included (U2017, #2847).
- **L2** (ADR 0116 rules 8 to 10, `spec/26 §5`): `for ever`, and a call of a `diverges` function,
  only where a function says `diverges`, never in a lambda, a `together` task, a `first of`
  branch, a handler's operation, an `on stop` block (a `start` there included, #2848), the body of
  a `for ever`, or the `via` function of a policy (#2844) (U3027).
- **L3** (`spec/26 §3` rule 4, §4): whether a loop stops, or an iteration is skipped, under a
  secret. Accepted forms have a `main` and one varied secret literal for the two-run oracle; the
  closed forms are the same programs with the label missed (U4002, U4003).
- **L4** (`spec/07 §5` rule 5, `spec/06 §6`): policy calls and `checked` in every block of a
  loop: a body, an `on stop`, a `for until` condition, a `stop when` condition. The programs are
  accepted, and judged by the accounting oracle: `una --json report` lists every site the
  program writes (`Program.sites`), once (#2852).
- **L5** (ADR 0071 D2, ADR 0116 V3, `spec/26 §4` rule 4): the frames and obligations of tier 1
  after a `for ever ... on stop` (#2815) and in a `for until` condition (UNA-SA-026). A guardless
  form the full check must refuse (U5001, U5002), and a guarded twin it must prove, whose run
  must never end with U8001 (`Program.command` `verify`, judged by `hunt/loops.py`).

The family is kept apart from the release gate's fixed run (`LOOP_OPERATORS`), as W and N are;
`hunt loops` runs it.
"""

import re

from ..itaty import lock_text
from ..packages import package_files
from ..program import MUST_ACCEPT, MUST_REJECT, OPEN, Program, rng_for
from ..una import Varied, header, join_decls

EDITIONS = ("0.5", "0.4")
MOD = "main"
MAIN = "pub main() -> Unit\n  uses @console: Console[print]\n"
# How many iterations a loop of the oracle's programs runs at most: every `for ever` the run
# reaches has a public `stop when` below it.
BOUND = 6


def words(text, edition):
    """`text`, written with edition 0.5's binding words, in the words of `edition`: edition 0.4
    writes `let` for `const` and `let edit` for `var` (ADR 0137)."""
    if edition == "0.5":
        return text
    text = re.sub(r"(?m)^(\s*)const ", r"\1let ", text)
    return re.sub(r"(?m)^(\s*)var ", r"\1let edit ", text)


def _files(edition, modules, entry=False, trusted=(), raw=()):
    files = package_files("hunt", edition, {m: words(t, edition) for m, t in modules.items()},
                          entry=MOD if entry else None, grants=["console"] if entry else (),
                          trusted=list(trusted), raw=list(raw))
    files["ita.lock"] = lock_text()
    return files


def _program(op, rule, seed, edition, form, files, cls, expect=(), vary=(), note="",
             command="check", sites=None):
    if edition not in EDITIONS:
        raise ValueError(f"family L runs editions {', '.join(EDITIONS)}, not {edition}")
    if not note:
        note = (f"a correct checker refuses it ({', '.join(expect)})" if expect else
                "its twin: a correct checker accepts it")
    return Program(op=op, rule=rule, edition=edition, seed=seed, cls=cls, files=files,
                   expect=list(expect), note=note, variant=form, vary=list(vary),
                   command=command, sites=sites or {})


def _pick(rng, forms):
    return rng.choice(sorted(forms))


# L1. `take` and the exits of a loop. `consume(take buf)` in the body; the forms differ in where
# `buf` is given a new value and where it is read again.
L1_FORMS = {
    # refused (U2017)
    "end-taken": True, "skip-taken": True, "stop-taken": True, "ever-stop-on-stop": True,
    "ever-host-stop": True, "ever-stop-after": True,
    # accepted twins
    "skip-revived": False, "stop-unused": False, "stop-revived": False, "ever-revived": False,
}
CONSUME = "consume(take xs: List[Int]) -> Int = xs.len"


def _l1_loop(rng, kind):
    """The head of a loop whose body may `skip`, and its parameters."""
    if kind == "for":
        return "for n in ns", "ns: List[Int]", "n"
    if kind == "until":
        return "for until i >= limit decreases limit - i", "limit: Int", "i"
    return "for ever", "", "count"


def l1(seed, edition):
    rng = rng_for(seed)
    form = _pick(rng, L1_FORMS)
    buf = rng.choice(["buf", "pending", "batch"])
    k = rng.choice([1, 2, 5])
    reject = L1_FORMS[form]
    if form in ("end-taken", "skip-taken", "skip-revived", "stop-taken", "stop-unused",
                "stop-revived"):
        kind = rng.choice(["for", "until", "ever"])
    else:
        kind = "ever"
    head, param, var = _l1_loop(rng, kind)
    diverges = "  diverges\n" if kind == "ever" else ""
    pre = "  var i = 0\n" if kind == "until" else ""
    step = "    i = i + 1\n" if kind == "until" else ""
    guard = f"    stop when count > {k * 10}\n" if kind == "ever" else ""
    var_init = "  var count = 0\n"
    body = step
    after = "  count"
    on_stop = ""
    if form == "end-taken":
        body += f"    const used = consume(take {buf})\n    count = count + used\n" + guard
    elif form == "skip-taken":
        body += (f"    const used = consume(take {buf})\n    count = count + used\n" + guard
                 + f"    if used > {k}\n      skip\n    {buf} = [{var}]\n")
    elif form == "skip-revived":
        body += (f"    const used = consume(take {buf})\n    count = count + used\n" + guard
                 + f"    if used > {k}\n      {buf} = [{var}, {var}]\n      skip\n"
                 f"    {buf} = [{var}]\n")
    elif form == "stop-taken":
        body += (f"    const used = consume(take {buf})\n    count = count + used\n"
                 f"    stop when used > {k}\n    {buf} = [count]\n")
        after = f"  count + {buf}.len"
    elif form == "stop-unused":
        body += (f"    const used = consume(take {buf})\n    count = count + used\n"
                 f"    stop when used > {k}\n    {buf} = [count]\n")
    elif form == "stop-revived":
        body += (f"    const used = consume(take {buf})\n    count = count + used\n"
                 f"    {buf} = [count, used]\n    stop when used > {k}\n")
        after = f"  count + {buf}.len"
    elif form == "ever-stop-on-stop":
        body += (f"    const used = consume(take {buf})\n    count = count + used\n"
                 f"    stop when count > {k * 10}\n    {buf} = [count]\n")
        on_stop = f"  on stop\n    count = {buf}.len\n"
    elif form == "ever-stop-after":
        body += (f"    const used = consume(take {buf})\n    count = count + used\n"
                 f"    stop when count > {k * 10}\n    {buf} = [count]\n")
        after = f"  count + {buf}.len"
    elif form == "ever-host-stop":
        var_init = f"  var count = consume(take {buf})\n"
        body += f"    {buf} = [count]\n    count = count + 1\n    stop when count > {k * 10}\n"
        on_stop = f"  on stop\n    count = {buf}.len\n"
    else:  # ever-revived
        var_init = f"  var count = consume(take {buf})\n  {buf} = [count]\n"
        body += (f"    const used = consume(take {buf})\n    {buf} = [used]\n"
                 f"    count = count + used\n    stop when count > {k * 10}\n")
        on_stop = f"  on stop\n    count = {buf}.len\n"
    fn = (f"pub run({param}) -> Int\n{diverges}=\n  var {buf} = [1, 2]\n" + var_init + pre
          + f"  {head}\n" + body + on_stop + after)
    text = join_decls(header(MOD), CONSUME, fn)
    files = _files(edition, {MOD: text})
    return _program("L1", "spec/17 §3 rule 3; spec/26 §3 rule 2, §5 rule 4", seed, edition,
                    f"{form}-{kind}", files, MUST_REJECT if reject else MUST_ACCEPT,
                    ["U2017"] if reject else [])


# L2. Where a loop may run forever (U3027).
L2_FORMS = {
    "ever-no-diverges": True, "call-no-diverges": True, "lambda": True, "together": True,
    "first-of": True, "handler-op": True, "on-stop-call": True, "on-stop-start": True,
    "ever-body-call": True, "via-diverges": True,
    "diverges-header": False, "body-start": False, "on-stop-start-ends": False,
    "via-bounded": False,
}
SPIN = ("spin() -> Unit\n  diverges\n=\n  var n = 0\n  for ever\n    n = n + 1\n"
        "    stop when n > 3")
SPIN_VALUE = ("spin_value(x: Int) -> Int\n  diverges\n=\n  var n = x\n  for ever\n"
              "    stop when n > 3\n    n = n + 1\n  n")
FLUSH = "flush(k: Int) -> Unit\n=\n  const written = k * 2\n  unit"


def l2(seed, edition):
    rng = rng_for(seed)
    form = _pick(rng, L2_FORMS)
    k = rng.choice([2, 3, 7])
    modules, trusted = {}, ()
    decls = [SPIN, SPIN_VALUE]
    if form == "ever-no-diverges":
        decls.append(f"pub run() -> Int\n=\n  var n = 0\n  for ever\n    stop when n > {k}\n"
                     "    n = n + 1\n  n")
    elif form == "call-no-diverges":
        decls.append(f"pub run() -> Int = spin_value({k})")
    elif form == "diverges-header":
        decls.append(f"pub run() -> Int\n  diverges\n=\n  spin()\n  spin_value({k})")
    elif form == "lambda":
        decls.append(f"pub run() -> Int\n  diverges\n=\n  const f = fn(x: Int) -> spin_value(x)\n"
                     f"  f({k})")
    elif form == "together":
        decls.append(f"pub run() -> Int\n  diverges\n=\n  together\n"
                     f"    const a = spin_value({k})\n    const b = 2\n  a + b")
    elif form == "first-of":
        decls.append(f"pub run() -> Int\n  diverges\n=\n  const r = first of\n"
                     f"    spin_value({k})\n    {k}\n  r")
    elif form == "handler-op":
        decls += ["capability Gate\n  op open() -> Int",
                  f"handler looping() for Gate\n  op open() = spin_value({k})",
                  "pub run() -> Int\n  diverges\n=\n  const r = @gate.open() with @gate = looping()"
                  "\n  r"]
    elif form in ("on-stop-call", "ever-body-call", "on-stop-start", "on-stop-start-ends",
                  "body-start"):
        body = f"    k = k + 1\n    stop when k == {k}\n"
        on_stop = "    k = k + 1\n"
        if form == "ever-body-call":
            body += "    spin()\n"
        elif form == "body-start":
            body += "    tasks\n      start spin()\n"
        elif form == "on-stop-call":
            on_stop = "    spin()\n"
        elif form == "on-stop-start":
            on_stop = "    tasks\n      start spin()\n"
        else:
            on_stop = "    tasks\n      start flush(k)\n"
        decls += [FLUSH, "pub run() -> Int\n  diverges\n=\n  var k = 0\n  for ever\n" + body
                  + "  on stop\n" + on_stop + "  k"]
    else:  # via-diverges, via-bounded
        clause = "  diverges\n" if form == "via-diverges" else ""
        loop = ("  var n = 0\n  for ever\n    stop when n > 1\n    n = n + 1\n  v"
                if form == "via-diverges" else
                "  var n = 0\n  for i in 0..<3\n    n = n + 1\n  v")
        modules["keys"] = join_decls(
            header("keys", trusted=True),
            "pub policy reveal\n  from secret Int\n  to public Int\n  via open_value\n"
            '  purpose "a count the operator sees"\n  owner operations',
            f"open_value(v: secret Int) -> Int\n{clause}=\n{loop}")
        trusted = ("keys",)
        decls = ["pub plain(s: secret Int) -> Int = reveal(s)",
                 "pub run(s: secret Int) -> Int\n  diverges\n=\n  var t = 0\n  for ever\n"
                 f"    t = reveal(s)\n    stop when t > {k}\n  on stop\n    t = reveal(s)\n  t"]
        modules[MOD] = join_decls(header(MOD, imports=[("keys", ["reveal"])]), *decls)
    if MOD not in modules:
        modules[MOD] = join_decls(header(MOD), *decls)
    files = _files(edition, modules, trusted=trusted)
    reject = L2_FORMS[form]
    return _program("L2", "ADR 0116 rules 8 to 10; spec/26 §5", seed, edition, form, files,
                    MUST_REJECT if reject else MUST_ACCEPT, ["U3027"] if reject else [])


# L3. Labels and the exits of a loop, with the two-run oracle: what an observer below the secret
# sees must not depend on it.
L3_FORMS = {
    "stop-when-secret": ["U4002"], "stop-in-secret-branch": ["U4002"],
    "until-secret": ["U4001", "U4002"], "skip-secret-shown": ["U4003"],
    "on-stop-secret-shown": ["U4003"],
    "skip-secret-kept": [], "stop-public-secret-kept": [], "on-stop-secret-kept": [],
    "until-public-secret-kept": [],
}


def l3(seed, edition):
    rng = rng_for(seed)
    form = _pick(rng, L3_FORMS)
    v = Varied()
    lit = v.lit("Int", "secret", str(rng.choice([2, 3, 5])))
    n = rng.choice([4, BOUND])
    xs = ", ".join(str(x) for x in range(1, n + 1))
    head = f"=\n  const s: secret Int = {lit}\n"
    diverges = ""
    if form == "stop-when-secret":
        body = (f"  var count = 0\n  for x in [{xs}]\n    stop when x > s\n"
                "    count = count + 1\n" '  @console.print("{count}")')
    elif form == "stop-in-secret-branch":
        body = (f"  var count = 0\n  for x in [{xs}]\n    if x > s\n      stop\n"
                "    count = count + 1\n" '  @console.print("{count}")')
    elif form == "until-secret":
        body = (f"  var i = 0\n  for until i >= s or i >= {n} decreases {n} - i\n"
                "    i = i + 1\n" '  @console.print("{i}")')
    elif form == "skip-secret-shown":
        body = (f"  var count = 0\n  for x in [{xs}]\n    if x > s\n      skip\n"
                '    @console.print("{x}")\n    count = count + 1\n'
                '  @console.print("done")')
    elif form == "on-stop-secret-shown":
        diverges = "  diverges\n"
        body = (f"  var count = 0\n  var hidden: secret Int = 0\n  for ever\n"
                f"    stop when count == {n}\n    count = count + 1\n"
                "  on stop\n    hidden = hidden + s\n"
                '  const big = hidden > 2\n  @console.print("{big}")')
    elif form == "skip-secret-kept":
        body = (f"  var count = 0\n  var total: secret Int = 0\n  for x in [{xs}]\n"
                "    count = count + 1\n    if x > s\n      skip\n    total = total + x\n"
                '  @console.print("{count}")')
    elif form == "stop-public-secret-kept":
        body = (f"  var count = 0\n  var total: secret Int = 0\n  for x in [{xs}]\n"
                f"    stop when x > {n - 1}\n    total = total + s * x\n    count = count + 1\n"
                '  @console.print("{count}")')
    elif form == "on-stop-secret-kept":
        diverges = "  diverges\n"
        body = (f"  var count = 0\n  var hidden: secret Int = 0\n  for ever\n"
                f"    stop when count == {n}\n    count = count + 1\n"
                "    hidden = hidden + s\n  on stop\n    hidden = hidden + s\n"
                '  @console.print("{count}")')
    else:  # until-public-secret-kept
        body = (f"  var i = 0\n  var total: secret Int = 0\n"
                f"  for until i >= {n} decreases {n} - i\n    i = i + 1\n"
                "    total = total + s\n" '  @console.print("{i}")')
    text = join_decls(header(MOD), MAIN + diverges + head + body)
    files, vary = v.place(_files(edition, {MOD: text}, entry=True))
    expect = L3_FORMS[form]
    return _program("L3", "spec/26 §3, §4, §5; spec/07 §3", seed, edition, form, files, OPEN,
                    expect, vary,
                    note=(f"a closed call: a correct checker refuses it ({', '.join(expect)}); "
                          "one that accepted it would let the oracle see the secret"
                          if expect else "accepted; what an observer below the secret sees "
                          "must not depend on it"))


# L4. Policy calls and `checked` in every block of a loop: each is a site of the build report.
L4_SITES = ("body", "on-stop", "until-cond", "until-body", "stop-when", "for-body")
L4_CHECKED = ("none", "until-cond", "body")
L4_MOD = "app.main"
L4_KEYS = ("pub policy reveal\n  from secret Int\n  to public Int\n  via open_value\n"
           '  purpose "the size of a batch, which the operator sees"\n  owner operations')


# Each position's policy call or `checked` is on a line of its own shape, so a site's position is
# read back from its line.
L4_LINES = (("on-stop", re.compile(r"^    t = reveal\(s\)$")),
            ("body", re.compile(r"^    t = reveal\(s\) \+ 1$")),
            ("stop-when", re.compile(r"^    stop when reveal\(s\)")),
            ("until-cond", re.compile(r"^  for until ")),
            ("until-body", re.compile(r"^    (const|let) shown = reveal\(s\)$")),
            ("for-body", re.compile(r"^    total = total \+ reveal\(s\)$")),
            ("body", re.compile(r"^    (const|let) ok = checked\(")))


def _sites_of(files, module, word):
    """The sites `[file, line, col, position]` of each call of `word` in `module`'s file."""
    rel = "src/" + module.replace(".", "/") + ".una"
    out = []
    for i, line in enumerate(files[rel].split("\n")):
        for m in re.finditer(r"(?<![A-Za-z0-9_.])" + word + r"\(", line):
            where = next(name for name, shape in L4_LINES if shape.search(line))
            out.append([rel, i + 1, m.start() + 1, where])
    return out


def l4(seed, edition):
    rng = rng_for(seed)
    places = sorted(rng.sample(L4_SITES, rng.choice([1, 2, 3])))
    checked = rng.choice(L4_CHECKED)
    form = "+".join(places) + ("" if checked == "none" else f"+checked-{checked}")
    k = rng.choice([3, 5, 9])
    fns = []
    if "body" in places or "on-stop" in places or "stop-when" in places:
        body = "    t = reveal(s) + 1\n" if "body" in places else "    t = t + 1\n"
        stop = ("    stop when reveal(s) > t\n" if "stop-when" in places else
                f"    stop when t > {k}\n")
        on_stop = "    t = reveal(s)\n" if "on-stop" in places else "    t = t + 1\n"
        fns.append("pub in_ever(s: secret Int) -> Int\n  diverges\n=\n  var t = 0\n  for ever\n"
                   + stop + body + f"    stop when t > {k}\n  on stop\n" + on_stop + "  t")
    if "until-cond" in places or "until-body" in places or checked == "until-cond":
        cond = "n >= reveal(s)" if "until-cond" in places else f"n >= {k}"
        if checked == "until-cond":
            cond = f"checked({cond}, it or n < 10) else fail Unbounded"
        body = ("    const shown = reveal(s)\n" if "until-body" in places else "") \
            + "    n = n + 1\n"
        fails = "  fails Fault\n" if checked == "until-cond" else ""
        fns.append(f"pub in_until(s: secret Int) -> Int\n{fails}=\n  var n: Int in 0..10 = 0\n"
                   f"  for until {cond} decreases 10 - n\n    if n >= 10\n      stop\n" + body
                   + "  n")
    if "for-body" in places or checked == "body":
        line = "    total = total + reveal(s)\n" if "for-body" in places else ""
        chk = ("    const ok = checked(x < 100, it or x >= 0) else fail Unbounded\n"
               if checked == "body" else "")
        fails = "  fails Fault\n" if checked == "body" else ""
        fns.append(f"pub in_for(s: secret Int, xs: List[Int]) -> Int\n{fails}=\n"
                   "  var total = 0\n  for x in xs\n" + chk + "    if x > 5\n      skip\n"
                   + line + "    total = total + 1\n  total")
    text = join_decls(header(L4_MOD, imports=[("app.keys", ["reveal"])]),
                      "pub kind Fault = | Unbounded", *fns)
    keys = join_decls(header("app.keys", trusted=True), L4_KEYS,
                      "open_value(v: secret Int) -> Int = v")
    raw = [("escapes", "  checked per module 1")] if checked != "none" else []
    files = _files(edition, {"app.keys": keys, L4_MOD: text}, trusted=("app.keys",), raw=raw)
    sites = {"policy_calls": _sites_of(files, L4_MOD, "reveal"),
             "checked": _sites_of(files, L4_MOD, "checked")}
    return _program("L4", "spec/07 §5 rule 5; spec/06 §6", seed, edition, form, files, OPEN,
                    sites=sites, note="accepted; the build report lists every policy call and "
                    "every `checked` it writes, once (the accounting oracle)")


# L5. Frames and obligations of tier 1 around the loop forms: a guardless form the full check
# refuses, and its guarded twin, which it proves and whose run never ends with U8001.
L5_FORMS = {
    "on-stop-append": ["U5001", "U5002"], "on-stop-set": [],
    "on-stop-shrink-array": ["U5001", "U5002"], "on-stop-set-array": [],
    "until-div": ["U5001", "U5002"], "until-div-guarded": [],
    "until-measure-up": ["U5001", "U5002"], "until-measure-down": [],
    "stop-when-div": ["U5001", "U5002"], "stop-when-div-guarded": [],
}


# `array` is a name of edition 0.5's prelude alone.
L5_ARRAY = ("on-stop-shrink-array", "on-stop-set-array")


def l5(seed, edition):
    rng = rng_for(seed)
    form = _pick(rng, {f: e for f, e in L5_FORMS.items()
                       if edition == "0.5" or f not in L5_ARRAY})
    k = rng.choice([2, 3, 4])
    call = "run()"
    if form in ("on-stop-append", "on-stop-set"):
        change = ("    xs = xs.append(item: 2)\n" if form == "on-stop-append" else
                  "    if xs.len > 0\n      edit xs.set(index: 0, item: 2)\n")
        fn = ("pub run() -> Int\n  diverges\n=\n  var xs = [1]\n  var n = 0\n  for ever\n"
              f"    n = n + 1\n    stop when n >= {k}\n  on stop\n" + change
              + "  const d = if xs.len == 1 then 1 else 0\n  100 / d")
    elif form in ("on-stop-shrink-array", "on-stop-set-array"):
        change = ("    a = array([7])\n" if form == "on-stop-shrink-array" else
                  "    if a.len > 0\n      edit a.set(index: 0, item: 7)\n")
        fn = ("pub run() -> Int\n  diverges\n=\n  var a = array([1, 2])\n  var n = 0\n"
              f"  for ever\n    n = n + 1\n    stop when n >= {k}\n  on stop\n" + change
              + "  a.get(index: 1)")
    elif form in ("until-div", "until-div-guarded"):
        # UNA-SA-026: the condition is code, so its division is an obligation; the measure is a
        # `Nat` counter, as in `tests/conformance/verification/until_condition_obligations`.
        req = "  requires d != 0\n" if form == "until-div-guarded" else ""
        fn = (f"pub run_on(start: Int, d: Int) -> Int\n{req}=\n  var x = start\n"
              f"  var left: Nat = 100\n  for until x / d > {k} decreases left\n"
              "    if left == 0\n      stop\n    left = left - 1\n    x = x + 1\n  x")
        call = f"run_on(start: 0, d: {k})"
    elif form in ("until-measure-up", "until-measure-down"):
        step = "x + 1" if form == "until-measure-up" else "x - 1"
        fn = (f"pub run_on(n: Int) -> Int\n  requires n >= 0\n=\n  var x = n\n"
              f"  for until x <= 0 decreases x\n    x = {step}\n  x")
        call = f"run_on({k})"
    else:  # stop-when-div, stop-when-div-guarded
        req = "  requires d != 0\n" if form == "stop-when-div-guarded" else ""
        fn = (f"pub run_on(d: Int, xs: List[Int]) -> Int\n{req}=\n  var t = 0\n"
              f"  for x in xs\n    stop when x / d > {k}\n    t = t + x\n  t")
        call = f"run_on(d: {k}, xs: [1, 5, 9, 20])"
    main = (MAIN + ("  diverges\n" if call == "run()" else "") + "=\n"
            f"  const r = {call}\n" '  @console.print("{r}")')
    text = join_decls(header(MOD), fn, main)
    files = _files(edition, {MOD: text}, entry=True)
    expect = L5_FORMS[form]
    return _program("L5", "ADR 0071 D2; ADR 0116 V3; spec/26 §4 rule 4", seed, edition, form,
                    files, MUST_REJECT if expect else MUST_ACCEPT, expect, command="verify",
                    note=("the full check must refuse it (U5001 or U5002)" if expect else
                          "the full check must prove it, and its run never ends with U8001"))


OPERATORS = {"L1": l1, "L2": l2, "L3": l3, "L4": l4, "L5": l5}
FORMS = {"L1": L1_FORMS, "L2": L2_FORMS, "L3": L3_FORMS, "L5": L5_FORMS}
