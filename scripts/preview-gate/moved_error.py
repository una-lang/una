"""The justification `moved-error` of the preview gate (ADR 0121, amendment of 2026-12-23, item 2).

The previous release and the candidate both refuse a program, and errors change place. An entry of
tests/conformance/preview-changes.toml of this kind has two more fields:

  moves  each pair of errors whose place differs, on the candidate's files:
         "U5001 src/m.una 20:37 -> 20:47"
  added  each error of the candidate that is in no pair: "U2002 src/m.una 299:6"

The gate pairs every error of the previous release with one of the candidate, one to one. An
error that both report at one place did not move: it is paired with itself, and no move may name
it. Every other one needs a pair of `moves`, with the same code in the same declaration (the
unindented one that holds the place), and there is at least one: a program in which no error
moved is no moved error, whatever else changed in it. It fails when an error is left over on
either side that `added` does not list. The obligations keep their number, their kinds and their
statuses (`obligations_kept`), and every run and test its result; each other difference is
printed for review, which judges that the rule of `ref` gives the new place and that each pair is
the same mistake.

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
# src/order.una, of entries that cite spec/29 §17 rule 1, need not be in one declaration nor be one
# to one. A closed list: a new pair needs a new amendment.
WAIVED_BASE = "v0.5.7"
WAIVED_RULE = "spec/29 §17 rule 1"
WAIVED = {
    "types/dense_f32_kind_earlier_values": {("16:30", "11:18"), ("18:30", "11:18"), ("24:15", "21:13"),
                                            ("32:9", "27:21")},
    "types/dense_f32_kind_later_values": {("13:30", "8:18"), ("15:30", "8:18"), ("21:15", "18:13"),
                                          ("29:9", "24:21")},
}


def waived(ctx, code, file, old, new):
    """Whether the amendment of ADR 0120 names this pair."""
    return (ctx.base_rev == WAIVED_BASE and ctx.entry["ref"] == WAIVED_RULE and code == "U2002"
            and file == "src/order.una" and (old, new) in WAIVED.get(ctx.path, ()))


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
    # An error that did not move is paired with itself, before any move is read.
    same = left & right
    left, right = left - same, right - same
    if not left:
        return "no error of the previous release changes place, so nothing moved"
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
            return (f"the previous release reports no {code} at {file} {old} that is not paired already"
                    + (": the candidate reports it there too, so it did not move" if same[source] else ""))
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


def obligations_kept(a, b):
    """Item (f): whether the obligations keep their number, their kinds and their statuses. The
    list is in the order of the places, so a move can change the order, which is no change by
    itself. An obligation whose id both documents have is compared by that id, which survives a
    move (`spec/12`): two obligations cannot exchange their results. The ids that only one
    document has are compared in order within each kind: nothing else says which of two of one
    kind is which, so an exchange of their statuses is refused."""
    def read(result):
        by_id = collections.defaultdict(list)
        for o in result["output"].get("obligations") or ():
            by_id[o.get("id")].append((o.get("kind"), o.get("status")))
        return result["output"].get("schema"), by_id

    def of_kinds(found, both):
        by_kind = collections.defaultdict(list)
        for name, whats in found.items():
            for kind, status in whats if name not in both else ():
                by_kind[kind].append(status)
        return by_kind
    (schema, was), (other, now) = read(a), read(b)
    both = was.keys() & now.keys()
    return schema == other and all(was[i] == now[i] for i in both) and of_kinds(was, both) == of_kinds(now, both)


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
    if not obligations_kept(a["obligations"], b["obligations"]):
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

    def check(name, verdict, documents, edits, want=None, base="v0.5.7", served=None):
        if served:
            documents = dict(documents, **{"--version": f"editions: 0.3, 0.4, 0.5, {served}"})
        f.scenario("moved error: " + name, verdict, documents, edits, want, base=base)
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
    same, other_report = two(["U5001 9:3"], ["U5001 9:3"])["n"], {"schema": "una.report/3", "native": {"linker": "x"}, "proven": 1}
    still = "nothing moved"
    check("a program in which no error moves and only the report differs fails", "FAIL",
          {"n": dict(same, report={"new": other_report})}, moved([]), still)
    check("one in which only the Core export differs fails", "FAIL",
          {"n": dict(same, core={"new": {"schema": "una.core/1", "modules": ["x"]}})}, moved([]), still)
    check("one in which only an error is added fails", "FAIL", two(["U5001 9:3"], ["U5001 9:3", "U2001 9:5"]),
          moved([], added=["U2001 src/main.una 9:5"]), still)
    both = ["U5001 9:3", "U5001 9:7"]
    check("two errors listed as if they changed places, with none moved, fail", "FAIL",
          {"n": dict(two(both, both)["n"], report={"new": other_report})},
          moved(["U5001 src/main.una 9:3 -> 9:7", "U5001 src/main.una 9:7 -> 9:3"]), still)
    check("an error that did not move, listed as moved through a chain, fails", "FAIL",
          two(["U5001 9:3", "U5001 9:5"], ["U5001 9:3", "U5001 9:7"]),
          moved(["U5001 src/main.una 9:3 -> 9:7", "U5001 src/main.una 9:5 -> 9:3"]), "so it did not move")
    check("two errors of one code that move together pass", "PASS",
          two(["U5001 9:3", "U5001 9:5"], ["U5001 9:7", "U5001 9:9"]),
          moved(["U5001 src/main.una 9:3 -> 9:7", "U5001 src/main.una 9:5 -> 9:9"]))
    check("a move of an error that the previous release does not report fails", "FAIL", one,
          moved(["U5001 src/main.una 9:3 -> 9:7", "U5001 src/main.una 9:4 -> 9:8"]))
    check("a stable edition has none", "FAIL", one, moved(edition="0.6", then=lambda: f.stable("0.6")),
          "is not a preview", served="0.6")
    check("a changelog line that names another edition fails", "FAIL", one, moved(then=lambda: f.write(
        "changelog.d/7-x.md", "- **x** (#7, a change of the edition `0.4` preview; kind: moved error)\n")))
    check("a changelog line of another issue fails", "FAIL", one, moved(then=lambda: f.write(
        "changelog.d/7-x.md", "- **x** (#8, a change of the edition `0.5` preview; kind: moved error)\n")))

    def warned(place, *codes):
        found = f.errors(place)
        found["doc"]["diagnostics"] += [dict(f.errors(f"{c} 9:1")["doc"]["diagnostics"][0], severity="warning") for c in codes]
        return found
    check("another warning beside the move fails", "FAIL",
          {"n": {"check": {"old": warned("U5001 9:3", "U7017"), "new": warned("U5001 9:7", "U7018")}}}, moved(), "warnings")
    check("a line that says another kind fails", "FAIL", one, moved(line="stricter"))

    def proofs(*statuses, kinds=("refinement",) * 9, ids="0123456789"):
        return {"schema": "una.obligations/1", "obligations": [
            {"id": i, "kind": k, "status": s} for i, k, s in zip(ids, kinds, statuses)]}

    def obliged(old, new):
        return two(["U5001 9:3"], ["U5001 9:7"], obligations={"old": old, "new": new})
    item_f = "number, kind or status"
    check("the same obligations pass", "PASS", obliged(proofs("proven", "refuted"), proofs("proven", "refuted")), moved())
    check("two obligations of one kind that exchange their statuses fail", "FAIL",
          obliged(proofs("refuted", "proven"), proofs("proven", "refuted")), moved(), item_f)
    check("two that exchange them and their order in the list fail", "FAIL",
          obliged(proofs("refuted", "proven", ids="ab"), proofs("refuted", "proven", ids="ba")), moved(), item_f)
    check("a refuted obligation that moves behind another one passes", "PASS",
          obliged(proofs("refuted", "proven", ids="ab"), proofs("proven", "refuted", ids="bc")), moved())
    check("two obligations of two kinds that change their order and their ids pass", "PASS",
          obliged(proofs("refuted", "proven", kinds=("refinement", "postcondition"), ids="ab"),
                  proofs("proven", "refuted", kinds=("postcondition", "refinement"), ids="cd")), moved())
    check("two of one kind that exchange their statuses, with new ids, fail", "FAIL",
          obliged(proofs("refuted", "proven", ids="ab"), proofs("proven", "refuted", ids="cd")), moved(), item_f)
    check("a new order in which one obligation took the other's status fails", "FAIL",
          obliged(proofs("refuted", "proven", ids="ab"), proofs("refuted", "proven", ids="bc")), moved(), item_f)
    check("an obligation of another kind fails", "FAIL",
          obliged(proofs("refuted"), proofs("refuted", kinds=("postcondition",))), moved(), item_f)
    check("an added obligation fails", "FAIL", obliged(proofs("refuted"), proofs("refuted", "proven")), moved(), item_f)
    check("an obligation whose id changes with its place passes, and the id is printed", "PASS",
          obliged(proofs("refuted", ids="a"), proofs("refuted", ids="b")), moved(), "`una obligations` differs at")

    def running(command, other, **case):
        return (two(["U5001 9:3"], ["U5001 9:7"], **{command: {"new": other}}),
                moved(then=lambda: f.case("types/n", body=f.BODY, **case)))
    for name, command, other, case in (
            ("run", "run", {"schema": "una.run/1", "status": "ok", "output": ["x"], "trace": []}, {"grant": "console"}),
            ("run's exit code", "run", {"exit": 1, "doc": {"schema": "una.run/1", "status": "ok", "output": [], "trace": []}},
             {"grant": "console"}),
            ("test", "test", {"schema": "una.test/2", "tests": ["x"]}, {"expect": ["test-pass t"]})):
        check(f"another result of the {name} fails", "FAIL", *running(command, other, **case), f"`una {command}` changed")
    check("a lost obligation fails", "FAIL", two(["U5001 9:3"], ["U5001 9:7"], obligations={
        "old": proofs("proven", "refuted"), "new": proofs("refuted")}), moved())
    check("a changed status fails", "FAIL", two(["U5001 9:3"], ["U5001 9:7"], obligations={
        "old": proofs("proven", "refuted"), "new": proofs("refuted", "refuted")}), moved())
    check("another difference, of the report, is printed", "PASS", two(["U5001 9:3"], ["U5001 9:7"], report={
        "new": {"schema": "una.report/3", "native": {"linker": "x"}, "proven": 1}}), moved(),
        "`una report` differs at /output/proven")

    # Stage 1 and the tag's own files: `types/k`, which the tag has with an error at 9:3.
    def kept(comment="", body=None, at="10:7", moves=("U5001 src/main.una 10:3 -> 10:7",), ref="spec/29 §5 rule 1",
             grant=""):
        def edits():
            f.case("types/k", body=(comment + f.BODY) if body is None else body, grant=grant,
                   expect=[f"error U5001 at src/main.una:{at}"])
            f.entry("types/k", "0.5", line="moved error", kind="moved-error", ref=ref, moves=list(moves))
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
    # Stage 1 alone: the expectations change, and both binaries say the same.
    check("stage 1: a changed place that the entry lists passes", "PASS", {}, kept(note))
    check("stage 1: a rule that the candidate lacks fails", "FAIL", {}, kept(note, ref="spec/29 §5 rule 99"), "no rule 99")
    edited = "beyond ordinary comments"
    check("stage 1: an edited source fails", "FAIL", {}, kept(body=note + f.BODY + "const extra = 1\n"), edited)
    check("an edited source with the expectations of the tag fails", "FAIL",
          {"k": {"check": {"old": f.errors("U5001 9:3"), "new": f.errors("U5001 9:7")}}},
          kept(body=f.BODY + "const extra = 1\n", at="9:3", moves=("U5001 src/main.una 9:3 -> 9:7",)), edited)
    check("stage 1: another changed expectation fails", "FAIL", {}, kept(note, grant="clock"), "not an error")
    check("stage 1: a place that changes only by a comment line is no move", "FAIL", {},
          kept(note, at="10:3", moves=()), still)
    check("stage 1: a deleted case has no moved error", "FAIL", {}, lambda: (
        kept(note)(), f.git("rm", "-rqf", "--ignore-unmatch", f"{f.gate.CONFORMANCE}/types/k"),
        f.remove(f"{f.gate.CONFORMANCE}/types/k")), "deleted or moved")
    check("a program of examples/ has none", "FAIL", one, lambda: (
        f.write("examples/new/ita.una", "ita new\n  version 0.1.0\n  edition 0.5\n"),
        f.write("examples/new/src/main.una", "-- key: n\n" + f.BODY),
        f.entry("examples/new", "0.5", line="moved error", kind="moved-error", ref="spec/29 §5 rule 1",
                moves=["U5001 src/main.una 9:3 -> 9:7"])), "does not have this conformance case")
    # ADR 0120, amendment of 2026-12-23, item 3: the closed list of eight pairs.
    order = "module m\n" + "".join(f"pub d{i}() -> Int = {i}\n" for i in range(2, 40))
    for path, listed in WAIVED.items():
        old = sorted({f"U2002 {a}" for a, _ in listed})
        new = sorted({f"U2002 {b}" for _, b in listed})
        moves = [f"U2002 src/order.una {a} -> {b}" for a, b in sorted(listed)]

        def edits(path=path, moves=tuple(moves), ref=WAIVED_RULE, file="src/order.una"):
            f.case(path, body=order, file=file)
            f.entry(path, "0.5", line="moved error", kind="moved-error", ref=ref, moves=list(moves))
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
        check(f"the four pairs for {key} under another rule fail", "FAIL", documents,
              lambda e=edits: e(ref="spec/29 §5 rule 1"))
        check(f"the four pairs for {key} against another release fail", "FAIL", documents, edits, base="v0.5.6")

        fewer = {key: {"check": dict(documents[key]["check"], new=f.errors(*new[1:], file="src/order.una"))}}
        check(f"the four pairs for {key} fail when the candidate lacks one of their places", "FAIL", fewer, edits,
              "the candidate reports no U2002")

        def under(code, file):
            return {key: {"check": {"old": f.errors(*(p.replace("U2002", code) for p in old), file=file),
                                    "new": f.errors(*(p.replace("U2002", code) for p in new), file=file)}}}
        check(f"the places for {key} under another code fail", "FAIL", under("U2001", "src/order.una"),
              lambda e=edits, m=moves: e(moves=tuple(x.replace("U2002", "U2001") for x in m)))
        check(f"the places for {key} in another file fail", "FAIL", under("U2002", "src/other.una"),
              lambda e=edits, m=moves: e(moves=tuple(x.replace("order.una", "other.una") for x in m), file="src/other.una"))
