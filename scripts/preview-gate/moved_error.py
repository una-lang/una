"""The justification `moved-error` of the preview gate (ADR 0121, amendment of 2026-12-23, item 2).

The previous release and the candidate both refuse a program, and errors change place. An entry of
tests/conformance/preview-changes.toml of this kind has two more fields:

  moves  each pair of errors whose place differs, on the candidate's files:
         "U5001 src/m.una 20:37 -> 20:47"
  added  each error of the candidate that is in no pair: "U2002 src/m.una 299:6"

The gate pairs every error of the previous release with one of the candidate, one to one: a pair
of `moves` with the same code in the same declaration (the unindented one that holds the place),
or else the same error at the same place. It fails when an error is left over on either side that
`added` does not list. The obligations keep their number, kinds and statuses, and every run and
test its result; each other difference is printed for review, which judges that the rule of `ref`
gives the new place and that each pair is the same mistake.

A case that the tag has may differ from it only in lines that are ordinary comments. A place in
the tag's file is then read as the place of the same line in the candidate's, so a line number
that changes for a comment is no move (item 2 (b)).

Cost: linear in the errors of the program, through hash maps, and in its files.
"""

import collections
import re

FIELDS = {"moves": list, "added": list}
MOVE = re.compile(r"(U[0-9]{4}) (\S+) ([0-9]+:[0-9]+) -> ([0-9]+:[0-9]+)")
ADDED = re.compile(r"(U[0-9]{4}) (\S+ [0-9]+:[0-9]+)")
EXPECTED = re.compile(r"(?:\S+\.una: )?expect: error (U[0-9]{4}) at (\S+):([0-9]+:[0-9]+)")
# ADR 0120, amendment of 2026-12-23, item 3: against v0.5.7 only, these pairs of U2002 in
# src/order.una need not be in one declaration nor be one to one. A closed list: a new pair needs
# a new amendment.
WAIVED_BASE = "v0.5.7"
WAIVED = {
    "types/dense_f32_kind_earlier_values": {("16:30", "11:18"), ("18:30", "11:18"), ("24:15", "21:13"),
                                            ("32:9", "27:21")},
    "types/dense_f32_kind_later_values": {("13:30", "8:18"), ("15:30", "8:18"), ("21:15", "18:13"),
                                          ("29:9", "24:21")},
}


def waived(ctx, code, file, old, new):
    """Whether the amendment of ADR 0120 names this pair."""
    return (ctx.base_rev == WAIVED_BASE and code == "U2002" and file == "src/order.una"
            and (old, new) in WAIVED.get(ctx.path, ()))


def declaration(text, line):
    """The line of the unindented declaration that holds `line`, or None. A line at column 1
    that is blank, a comment or doc comment, or the `=` before a body starts none."""
    for number, text_line in reversed(list(enumerate(text.splitlines()[:line], 1))):
        if text_line and not text_line[0].isspace() and not text_line.startswith(("--", "=")):
            return number
    return None


def code_lines(text):
    """The numbers of the lines that are not only an ordinary comment."""
    return [n for n, line in enumerate(text.splitlines(), 1)
            if not (line.lstrip(" \t").startswith("--") and not line.lstrip(" \t").startswith("---"))]


def read_as_candidate(gate, ctx, places):
    """The places of errors in the tag's files, as places of the same lines of the candidate's."""
    maps = {}
    out = []
    for code, where in places:
        file, _, at = where.rpartition(" ")
        if file not in maps:
            old = ctx.base.text(f"{gate.CONFORMANCE}/{ctx.path}/{file}", required=False) or ""
            new = ctx.cand.text(f"{gate.CONFORMANCE}/{ctx.path}/{file}", required=False) or ""
            maps[file] = dict(zip(code_lines(old), code_lines(new)))
        line, column = at.split(":")
        out.append((code, f"{file} {maps[file].get(int(line), 0)}:{column}"))
    return out


def pairs(gate, ctx, before, after):
    """Why the errors are not paired as items (a) and (b) ask, or None."""
    left, right = collections.Counter(before), collections.Counter(after)
    if not left or not right:
        return "both releases must refuse the program"
    added = []
    for item in ctx.entry.get("added", ()):
        m = ADDED.fullmatch(item)
        if not m:
            return f"`added` is not \"U0000 FILE L:C\": {item!r}"
        added.append((m[1], m[2]))
    seen, shared = set(), set()
    for item in ctx.entry.get("moves", ()):
        m = MOVE.fullmatch(item)
        if not m or m[3] == m[4]:
            return f"`moves` is not \"U0000 FILE L:C -> L:C\" of two places: {item!r}"
        code, file, old, new = m.groups()
        source, target = (code, f"{file} {old}"), (code, f"{file} {new}")
        if left[source] < 1:
            return f"the previous release reports no {code} at {file} {old} that is not paired already"
        left[source] -= 1
        if waived(ctx, code, file, old, new) and item not in seen:
            seen.add(item)
            shared.add(target)
            continue
        if right[target] < 1:
            return f"the candidate reports no {code} at {file} {new} that is not paired already"
        right[target] -= 1
        text = ctx.cand.text(f"{gate.CONFORMANCE}/{ctx.path}/{file}", required=False) or ""
        homes = {declaration(text, int(at.split(":")[0])) for at in (old, new)}
        if len(homes) != 1 or None in homes:
            return f"{item!r} leaves its declaration"
    for target in shared:
        if right[target] < 1:
            return f"the candidate reports no {target[0]} at {target[1]}"
        right[target] -= 1
    lost = left - right
    if lost:
        return "an error is lost, or moved and not listed: " + ", ".join(" at ".join(x) for x in sorted(lost))
    extra = right - left
    if extra != collections.Counter(added):
        return ("the candidate's errors in no pair are " + (", ".join(" at ".join(x) for x in sorted(extra)) or "none")
                + ", and `added` lists " + (", ".join(" at ".join(x) for x in sorted(added)) or "none"))
    return None


def same_files(gate, ctx):
    """Item (e): why the case's files are not the tag's, or None."""
    was, now = ctx.old.get(ctx.path), ctx.new.get(ctx.path)
    if now is None:
        return "the candidate does not have this conformance case"
    if was is not None and gate.source_edited(ctx.base, ctx.cand, was, now):
        return f"its files differ from {ctx.base_rev}'s beyond ordinary comments (item (e))"
    return None


def change(gate, ctx, was, now):
    """Stage 1: the expectations of a case that the tag has."""
    if now is None:
        return "a deleted or moved case has no moved error", []
    problem = gate.spec_rule(ctx.cand, ctx.entry["ref"]) or same_files(gate, ctx)
    if problem:
        return problem, []

    def split(expect):
        errors, rest = [], []
        for line in expect[0]:
            m = EXPECTED.fullmatch(line)
            errors.append((m[1], f"{m[2]} {m[3]}")) if m else rest.append(line)
        return errors, (rest, expect[1])
    (before, kept), (after, still) = split(was.expect), split(now.expect)
    if kept != still:
        return "an expectation that is not an error changed too", []
    return pairs(gate, ctx, read_as_candidate(gate, ctx, before), after), []


def every_difference(a, b, path=""):
    """The JSON pointers at which two documents differ."""
    if isinstance(a, dict) and isinstance(b, dict):
        for key in list(a) + [k for k in b if k not in a]:
            if key not in a or key not in b:
                yield f"{path}/{key}"
            else:
                yield from every_difference(a[key], b[key], f"{path}/{key}")
    elif isinstance(a, list) and isinstance(b, list) and len(a) == len(b):
        for i, (x, y) in enumerate(zip(a, b)):
            yield from every_difference(x, y, f"{path}/{i}")
    elif a != b or type(a) is not type(b):
        yield path or "/"


def obligations(result):
    """The kinds and statuses of a program's obligations, counted, and the document's schema."""
    doc = result["output"]
    return doc.get("schema"), collections.Counter((o.get("kind"), o.get("status")) for o in doc.get("obligations") or ())


def outcome(result):
    """A run's or a test's result, without the places of the errors that refuse the program."""
    doc = dict(result["output"])
    doc["diagnostics"] = sorted(str(d.get("code")) for d in doc.get("diagnostics") or ())
    return result["exit"], doc


def difference(gate, ctx, program, detail):
    """Stage 2: (why the entry does not hold, or None; the lines to log)."""
    problem = gate.spec_rule(ctx.cand, ctx.entry["ref"]) or same_files(gate, ctx)
    if problem:
        return problem, []
    a, b = detail["base"], detail["candidate"]
    before, after = detail["places"]["base"], detail["places"]["candidate"]
    if program.revision == "base":
        before, after = read_as_candidate(gate, ctx, before), read_as_candidate(gate, ctx, after)
    problem = pairs(gate, ctx, before, after)
    if problem:
        return problem, []

    def warnings(side, places):
        codes = collections.Counter(d["code"] for d in detail[side]["check"]["output"].get("diagnostics") or ())
        return codes - collections.Counter(code for code, _ in places)
    if warnings("base", before) != warnings("candidate", after):
        return "its warnings changed too", []
    if obligations(a["obligations"]) != obligations(b["obligations"]):
        return "its obligations changed in number, kind or status (item (f))", []
    for command in ("run", "test"):
        if command in a and outcome(a[command]) != outcome(b[command]):
            return f"its `una {command}` changed (item (f))", []
    notes = []
    for command in a:
        if command != "check":
            notes += [f"moved error: `una {command}` differs at {at}, for review (item (f))"
                      for at in every_difference(a[command], b[command])]
    return None, notes


def self_test(fixture):
    """The conformance of the amendment for this kind, on the repository of fixture.py."""
    f = fixture

    def moved(moves=("U5001 src/main.una 9:3 -> 9:7",), path="types/n", ref="spec/29 §5 rule 1", line="moved error",
              edition="0.5", then=None, **more):
        def edits():
            f.case(path, edition=edition, body=f.BODY)
            f.entry(path, edition, line=line, kind="moved-error", ref=ref, moves=list(moves), **more)
            if then:
                then()
        return edits

    def two(old, new, **more):
        return {"n": {"check": {"old": f.errors(*old), "new": f.errors(*new)}, **more}}
    one = two(["U5001 9:3"], ["U5001 9:7"])

    def check(name, verdict, documents, edits, want=None):
        f.scenario("moved error: " + name, verdict, documents, edits, want)
    check("a move in one declaration passes", "PASS", one, moved())
    check("edition 0.3 admits it", "PASS", one, moved(edition="0.3"))
    check("an unmoved error is paired with itself", "PASS",
          two(["U5001 9:3", "U2001 12:3"], ["U5001 9:7", "U2001 12:3"]), moved())
    check("a move to another declaration fails", "FAIL", two(["U5001 9:3"], ["U5001 12:3"]),
          moved(["U5001 src/main.una 9:3 -> 12:3"]))
    check("a lost error fails", "FAIL", two(["U5001 9:3", "U2001 12:3"], ["U5001 9:7"]), moved())
    check("a changed code fails", "FAIL", two(["U5001 9:3"], ["U5002 9:7"]), moved())
    check("a move that the entry does not list fails", "FAIL",
          two(["U5001 9:3", "U5001 12:3"], ["U5001 9:7", "U5001 12:5"]), moved())
    check("two errors in one pair fail", "FAIL", two(["U5001 9:3", "U5001 9:5"], ["U5001 9:7"]),
          moved(["U5001 src/main.una 9:3 -> 9:7", "U5001 src/main.una 9:5 -> 9:7"]))
    check("an added error that the entry lists passes", "PASS", two(["U5001 9:3"], ["U5001 9:7", "U2001 12:3"]),
          moved(added=["U2001 src/main.una 12:3"]))
    check("an added error that the entry does not list fails", "FAIL",
          two(["U5001 9:3"], ["U5001 9:7", "U2001 12:3"]), moved())
    check("a program that one release accepts fails", "FAIL", two(["U5001 9:3"], []), moved())
    check("a rule that the candidate lacks fails", "FAIL", one, moved(ref="spec/29 §5 rule 99"))
    check("a line that says another kind fails", "FAIL", one, moved(line="stricter"))

    def proofs(*statuses):
        return {"schema": "una.obligations/1", "obligations": [
            {"id": str(i), "kind": "refinement", "status": s} for i, s in enumerate(statuses)]}
    check("a lost obligation fails", "FAIL", two(["U5001 9:3"], ["U5001 9:7"], obligations={
        "old": proofs("proven", "refuted"), "new": proofs("refuted")}), moved())
    check("a changed status fails", "FAIL", two(["U5001 9:3"], ["U5001 9:7"], obligations={
        "old": proofs("proven", "refuted"), "new": proofs("refuted", "refuted")}), moved())
    check("another difference, of the report, is printed", "PASS", two(["U5001 9:3"], ["U5001 9:7"], report={
        "new": {"schema": "una.report/3", "native": {"linker": "x"}, "proven": 1}}), moved(),
        "`una report` differs at /output/proven")

    # Stage 1 and the tag's own files: `types/k`, which the tag has with an error at 9:3.
    def kept(comment="", body=None, at="10:7", moves=("U5001 src/main.una 10:3 -> 10:7",)):
        def edits():
            f.case("types/k", body=(comment + f.BODY) if body is None else body, expect=[f"error U5001 at src/main.una:{at}"])
            f.entry("types/k", "0.5", line="moved error", kind="moved-error", ref="spec/29 §5 rule 1", moves=list(moves))
        return edits

    def by_file(old, new):
        # The stand-in reads the place from the file it is given: the tag's, or the candidate's
        # with one line more.
        return {"k": {"check": {"old": f.errors(old), "new": f.errors(new)}},
                "k2": {"check": {"old": f.errors("U5001 10:3"), "new": f.errors("U5001 10:7")}}}
    note = "-- key2: k2\n"
    check("a case of the tag with a comment line more: that line is no move", "PASS",
          by_file("U5001 9:3", "U5001 9:7"), kept(note))
    check("a case of the tag with an edited source fails", "FAIL", by_file("U5001 9:3", "U5001 9:7"),
          kept(body=note + f.BODY + "const extra = 1\n"))
    # ADR 0120, amendment of 2026-12-23, item 3: the closed list of eight pairs.
    order = "module m\n" + "".join(f"pub d{i}() -> Int = {i}\n" for i in range(2, 40))
    for path, listed in WAIVED.items():
        old = sorted({f"U2002 {a}" for a, _ in listed})
        new = sorted({f"U2002 {b}" for _, b in listed})
        moves = [f"U2002 src/order.una {a} -> {b}" for a, b in sorted(listed)]

        def edits(path=path, moves=tuple(moves)):
            f.case(path, body=order, file="src/order.una")
            f.entry(path, "0.5", line="moved error", kind="moved-error", ref="spec/29 §5 rule 1", moves=list(moves))
        key = path.split("/")[1]
        documents = {key: {"check": {"old": f.errors(*old, file="src/order.una"), "new": f.errors(*new, file="src/order.una")}}}
        check(f"the four pairs that ADR 0120 names for {key} pass", "PASS", documents, edits)
        ninth = {key: {"check": {"old": f.errors(*old, "U2002 35:9", file="src/order.una"),
                                 "new": f.errors(*new, file="src/order.una")}}}
        check(f"a ninth pair for {key} fails", "FAIL", ninth,
              lambda e=edits, p=path, m=moves: e(p, tuple(m) + (f"U2002 src/order.una 35:9 -> {new[0][6:]}",)))
        other = {"n": documents[key]}
        check(f"the same pairs as {key}'s in another case fail", "FAIL", other,
              lambda e=edits, m=moves: e("types/n", tuple(m)))
