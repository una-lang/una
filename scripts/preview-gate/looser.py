"""The justification `looser` of the preview gate (ADR 0121, amendment of 2026-12-26, item 1).

The previous release's `una` refuses the program, and the candidate's accepts it or refuses it with
fewer errors. An entry of tests/conformance/preview-changes.toml of this kind has, in edition 0.3
alone, one more field:

  permits  the sentence of the candidate's `spec/13 §7` that lets a release accept what is newly
           accepted in that edition

The gate checks that errors are lost, that each error of the candidate has the code of one that the
previous release reports in the same declaration, that `ref` is a rule of the candidate that the
rule 6 line names, that the files are the tag's where the tag has the case, and `permits`: a whole
sentence of the section that says MAY and stands under a record of PERMITTING. It prints each lost
error and each grant that the case holds. Review judges that the rule makes valid what is newly
accepted, that `permits` covers it, and that no authority, label or trust is widened.

Cost: the files that hold an error, and `spec/13` of the candidate, per entry.
"""

import collections
import re

import addition
import moved_error

FIELDS = {"permits": str}
# The records whose allowances are the exceptions of edition 0.3 (rule 13, and item 2 of the amendment).
PERMITTING = ("0103", "0104", "0114", "0121")
# What names the record of the sentences after it: `(ADR 0103.)`, `(v0.3, ADR 0104.)`, `(ADR 0121, amendment of ....)`.
NAMED = re.compile(r"\((?:v[0-9.]+, )?ADR ([0-9]{4})\b[^()]*\.\)")


def permitted(gate, ctx):
    """Why `permits` does not allow the acceptance in the entry's edition, or None."""
    quote = ctx.entry.get("permits")
    if ctx.edition != "0.3":
        return None if quote is None else "`permits` is a field of edition 0.3 alone"
    text = ctx.cand.text(gate.SPEC)
    head = re.search(r"^## 7\.", text, re.MULTILINE)
    end = re.compile(r"^## ", re.MULTILINE).search(text, head.end()) if head else None
    section = addition.plain(text[head.end():end.start() if end else len(text)]) if head else ""
    if not addition.sentence(section, quote or ""):
        return "edition 0.3: `permits` is not a sentence of the candidate's spec/13 §7"
    quote = addition.plain(quote)
    if not re.search(r"\bMAY\b", quote):
        return "edition 0.3: the sentence of `permits` does not say MAY, so it allows nothing"
    records = NAMED.findall(section.partition(quote)[0].rpartition("\n")[2])
    if not records or records[-1] not in PERMITTING:
        return f"edition 0.3: the sentence of `permits` stands under no record of {', '.join(PERMITTING)}"
    return None


def pairs(gate, ctx, before, after):
    """Why the candidate's errors are not fewer, each of a code of its declaration, or None."""
    if not before:
        return "the previous release does not refuse the program"
    if len(after) >= len(before):
        return f"the candidate reports {len(after)} errors and the previous release {len(before)}, so nothing is looser"

    def home(code, where):
        file, _, at = where.rpartition(" ")
        if not file.endswith(".una") or file.endswith("ita.una"):
            return code, file, at
        text = ctx.cand.text(f"{gate.CONFORMANCE}/{ctx.path}/{file}", required=False) or ""
        return code, file, moved_error.declaration(text, int(at.split(":")[0]))
    known = {home(*error) for error in before}
    new = sorted(error for error in after if home(*error) not in known)
    if new:
        return ("the previous release reports no error of this code in the same declaration: "
                + ", ".join(" at ".join(error) for error in new))
    return None


def judge(gate, ctx, before, after):
    """(why the entry does not hold, or None; the lines to log), for the errors of both releases."""
    problem = (gate.spec_rule(ctx.cand, ctx.entry["ref"]) or moved_error.same_files(gate, ctx)
               or permitted(gate, ctx) or pairs(gate, ctx, before, after))
    if problem:
        return problem, []
    lost = collections.Counter(before) - collections.Counter(after)
    return None, ([f"looser: only the previous release reports {code} at {where}, for review" for code, where in sorted(lost.elements())]
                  + [f"looser: the case holds `{grant}`, for review" for grant in sorted(gate.case_grants(ctx.cand, ctx.new[ctx.path]))])


def change(gate, ctx, was, now):
    """Stage 1: the expectations of a case that the tag has."""
    if now is None:
        return "a deleted or moved case cannot be shown looser", []

    def errors(expect):
        found = [moved_error.EXPECTED.fullmatch(line) for line in expect[0] if "expect: error" in line]
        return None if None in found else [(m[1], f"{m[2]} {m[3]}") for m in found]
    before, after = errors(was.expect), errors(now.expect)
    if before is None or after is None:
        return "an `error` expectation does not read", []
    if any(code.startswith("U6") for code, _ in before + after):
        return "a run-time fault is no refusal, so its change is not looser", []
    return judge(gate, ctx, moved_error.read_as_candidate(gate, ctx, before), after)


def difference(gate, ctx, program, detail):
    """Stage 2: (why the entry does not hold, or None; the lines to log)."""
    before, after = detail["places"]["base"], detail["places"]["candidate"]
    if program.revision == "base":
        before, after = (moved_error.read_as_candidate(gate, ctx, places) for places in (before, after))
    return judge(gate, ctx, before, after)


def self_test(fixture):
    """The conformance of the amendment for this kind, on the repository of fixture.py."""
    f = fixture
    allows = "A later release MAY also accept a value of this shape."
    marked = f"(ADR 0121, amendment of a day.) {allows}"

    def loosened(edition="0.5", ref="spec/29 §5 rule 1", line="looser, `spec/29 §5 rule 1`", spec=marked, then=None, path="types/n", **more):
        def edits():
            f.case(path, edition=edition, body=f.BODY)
            text = open(f"{f.repo}/{f.gate.SPEC}", encoding="utf-8").read()
            f.write(f.gate.SPEC, text.replace(f.PERMITS, f"{f.PERMITS} {spec}"))
            f.entry(path, edition, line=line, kind="looser", ref=ref, **more)
            if then:
                then()
        return edits

    def two(old, new, **more):
        return {"n": {"check": {"old": f.errors(*old), "new": f.errors(*new)}, **more}}
    one = two(["U5001 9:3"], [])

    def check(name, verdict, documents, edits, want=None, served=None):
        if served:
            documents = dict(documents, **{"--version": f"editions: 0.3, 0.4, 0.5, {served}"})
        f.scenario("looser: " + name, verdict, documents, edits, want)
    for edition in ("0.4", "0.5"):
        check(f"a refused program that is accepted passes in edition {edition}, and the lost error is printed", "PASS",
              one, loosened(edition), "only the previous release reports U5001 at src/main.una 9:3")
    check("fewer errors, each of a code of its declaration, pass", "PASS",
          two(["U5001 9:3", "U5001 9:5", "U5001 12:3"], ["U5001 9:7", "U5001 12:3"]), loosened())
    check("an error of another code fails", "FAIL", two(["U5001 9:3", "U5001 9:5"], ["U5002 9:3"]), loosened(), "no error of this code")
    check("an error in another declaration fails", "FAIL", two(["U5001 9:3", "U5001 9:5"], ["U5001 12:3"]), loosened(), "same declaration")
    check("one error lost and one added fail", "FAIL", two(["U5001 9:3"], ["U5001 9:5"]), loosened(), "nothing is looser")
    check("a program that is newly refused fails", "FAIL", two([], ["U5001 9:3"]), loosened(), "does not refuse")
    check("two releases that accept the program fail", "FAIL",
          two([], [], report={"new": {"schema": "una.report/3", "proven": 1}}), loosened(), "does not refuse")
    check("a rule that the candidate lacks fails", "FAIL", one, loosened(ref="spec/29 §5 rule 99", line="looser, `spec/29 §5 rule 99`"))
    check("a line that names another rule fails", "FAIL", one, loosened(line="looser, `spec/29 §5 rule 2`"), "no rule 6 entry")
    check("a line that says only soundness fails", "FAIL", one, loosened(line="soundness, `spec/29 §5 rule 1`"), "no rule 6 entry")
    check("`permits` in another edition fails", "FAIL", one, loosened(permits=allows), "edition 0.3 alone")
    check("a grant of the case is printed for review", "PASS", one, loosened(then=lambda: f.case(
        "types/n", body=f.BODY, manifest="\ntrusted\n  m\n")), "the case holds `trusted: m`")
    check("edition 0.3 with a sentence that allows it passes", "PASS", one, loosened("0.3", permits=allows))
    check("edition 0.3 with none fails", "FAIL", one, loosened("0.3"), "is not a sentence")
    check("edition 0.3 with a fragment fails", "FAIL", one, loosened("0.3", permits="A later release MAY also accept"), "is not a sentence")
    check("edition 0.3 with a sentence that allows nothing fails", "FAIL", one,
          loosened("0.3", spec="(ADR 0121.) Stricter concerns programs of this shape alone.",
                   permits="Stricter concerns programs of this shape alone."), "does not say MAY")
    check("edition 0.3 with a sentence under a record that rule 13 does not list fails", "FAIL", one,
          loosened("0.3", spec=marked.replace("0121", "0999"), permits=allows), "stands under no record")
    check("edition 0.3 with a sentence under no record fails", "FAIL", one, loosened("0.3", spec=allows, permits=allows), "stands under no record")
    check("a stable edition has none", "FAIL", one, loosened("0.6", then=lambda: f.stable("0.6")), "is not a preview", served="0.6")

    def edited(expect, body=f.BODY, **more):
        def edits():
            loosened(path="types/k", **more)()
            f.case("types/k", body=body, expect=expect)
        return edits
    check("the expectations of a case of the tag, looser at both stages, pass", "PASS",
          {"k": {"check": {"old": f.errors("U5001 9:3"), "new": f.errors()}}}, edited(["ok"]))
    check("the same with other files fails", "FAIL",
          {"k": {"check": {"old": f.errors("U5001 9:3"), "new": f.errors()}}}, edited(["ok"], f.BODY.replace("1\n", "3\n")), "beyond ordinary comments")

    def exported():
        def edits():
            f.case("types/n", edition="0.3", body=f.BODY)
            f.entry("types/n", "0.3", line="conformance fix, `spec/29 §5 rule 1`", kind="conformance-fix", ref="spec/29 §5 rule 1")
        return edits

    def proof(status):
        return {"schema": "una.obligations/1", "obligations": [{"id": "a", "kind": "refinement", "status": status}]}
    core = {"new": {"schema": "una.core/1", "modules": ["x"]}}
    f.scenario("conformance fix in 0.3: only the Core export differs, passes", "PASS", {"n": {"core": core}}, exported())
    f.scenario("conformance fix in 0.3: an acceptance fails", "FAIL", one, exported(), "both releases accept")
    f.scenario("conformance fix in 0.3: a program that both releases refuse fails", "FAIL",
               two(["U5001 9:3"], ["U5001 9:3"], core=core), exported(), "both releases accept")
    f.scenario("conformance fix in 0.3: another status of an obligation fails", "FAIL",
               {"n": {"obligations": {"old": proof("unknown"), "new": proof("proven")}, "core": core}}, exported(), "`una obligations` differs")
    f.scenario("conformance fix in 0.3: another output of a run fails", "FAIL",
               {"n": {"run": {"new": {"schema": "una.run/1", "status": "ok", "output": ["x"], "trace": []}}, "core": core}},
               lambda: (exported()(), f.case("types/n", edition="0.3", body=f.BODY, grant="console")), "`una run` differs")
