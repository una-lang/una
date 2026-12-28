"""An internal error of the previous release alone (docs/release-gates.md §2, "The preview gate",
stage 2).

Exit code 3 makes a program INCOMPLETE, since two binaries that fail alike must never read as "no
change". When the previous release's `una` alone ends so on a new conformance case, that is a
difference, which an entry of kind `fix` or `conformance-fix` justifies like any other. The entry
says what the gate then checks, in three fields more:
  - `previous-internal-error = "U8001 FILE L:C MESSAGE"`: the only error of each command of the
    previous binary that ends with exit code 3 and lists diagnostics;
  - `obligations = "2 proven, 1 refuted"`, or "none": the statuses of the candidate's obligations;
  - `written = "area/case"`, where the program can be written so that the previous release answers
    it: a case of the candidate, compared by itself between the two binaries, whose report and Core
    export the candidate must give for this case too, but for the report's `inferred` and the
    source positions of the Core export.
The candidate must give exactly what the case expects: each command ends with exit code 0 or 1,
`check` gives the case's errors and no other diagnostic, and a run prints the case's lines. Where
one of these does not hold the program is INCOMPLETE, as it is without such an entry.

Cost: O(1) per command beyond reading its document.
"""

import collections
import json
import os
import re

FIELD = "previous-internal-error"
FIELDS = {FIELD: str, "obligations": str}
WRITTEN = "written"
KINDS = ("fix", "conformance-fix")
ERROR = re.compile(r"U8001 (\S+) ([1-9][0-9]*):([1-9][0-9]*) (\S.*)", re.DOTALL)
COUNTS = re.compile(r"none|[1-9][0-9]* [a-z_]+(, [1-9][0-9]* [a-z_]+)*")
DIRECTIVE = re.compile(r"(?:\S+\.una: )?expect: (.*)")
EXPECTED = re.compile(r"error (U[0-9]{4}) at (\S+):([0-9]+):([0-9]+)")
PRINTED = re.compile(r'expect: run-output "(.*)"')
# The start of the log's line of such a case, which the PASS line reads.
NAMED = "internal error of the previous release alone: "

# What an entry asks for a program: the U8001 as (file, line, column, message), the counts of the
# obligations by status, the errors and the printed lines that the case expects, the program of
# `written` or None, and why the entry covers nothing whatever the binaries do, or None.
Request = collections.namedtuple("Request", "error obligations errors printed written refusal")


def fields(entry):
    """The fields of this module that an entry has, each of its shape; without the first, none."""
    if entry.get("kind") not in KINDS or FIELD not in entry:
        return set()
    if not all(isinstance(entry.get(k), str) for k in FIELDS) or not ERROR.fullmatch(entry[FIELD]) \
            or not COUNTS.fullmatch(entry["obligations"]):
        return set()
    return set(FIELDS) | ({WRITTEN} if isinstance(entry.get(WRITTEN), str) else set())


def expected(expect):
    """What a case expects: (its errors of `una check`, sorted, [] for a program that it accepts, and
    its printed lines), or None for a case that expects anything else, such as a run-time error."""
    found = [DIRECTIVE.fullmatch(line) for line in expect[0] if "grant: " not in line]
    printed = [PRINTED.fullmatch(line) for line in expect[1]]
    if not all(found) or not all(printed) or not (found or printed):
        return None
    lines = [re.sub(r'\\(["\\])', r"\1", m[1]) for m in printed]
    told = [m[1] for m in found]
    if told in ([], ["ok"]):
        return [], lines
    errors = [EXPECTED.fullmatch(line) for line in told]
    if printed or not all(errors) or any(m[1] == "U8001" or m[1].startswith("U6") for m in errors):
        return None
    return sorted((m[1], m[2], int(m[3]), int(m[4])) for m in errors), lines


def request(entries, path, base, old, new, make):
    """What an entry asks for the candidate's case `path`, or None. `entries` maps (case, edition) to
    the entry's fields, `base` is the previous tag, `old` and `new` its cases and the candidate's, and
    `make` builds the program of a case."""
    case = new[path]
    entry = entries.get((path, case.edition))
    if entry is None:
        return None
    m, refusal, twin = ERROR.fullmatch(entry[FIELD]), None, None
    counts = {} if entry["obligations"] == "none" else dict(
        reversed(part.split(" ")) for part in entry["obligations"].split(", "))
    what = expected(case.expect)
    if any(p.startswith(f"tests/conformance/{path}/") for p in base.blobs):
        refusal = "the previous release has a file under the case's path"
    elif any(c.files == case.files for c in old.values()):
        refusal = "the previous release has a case with the same files"
    elif what is None:
        refusal = "the case expects something other than `ok`, errors of `una check` or printed lines"
    if WRITTEN in entry and refusal is None:
        other = new.get(entry[WRITTEN])
        if other is None or other.edition != case.edition or entry[WRITTEN] == path:
            refusal = f"`{WRITTEN}` names no other case of this edition"
        elif (entry[WRITTEN], other.edition) in entries:
            refusal = f"the previous release does not answer the case of `{WRITTEN}` either"
        else:
            twin = make(other)
    errors, printed = what or ([], [])
    return Request((m[1], int(m[2]), int(m[3]), m[4]), {k: int(v) for k, v in counts.items()},
                   errors, printed, twin, refusal)


def document(error, schemas, command, code, text):
    """The document of a command of the previous binary that ends with the internal error `error`, or
    None. Its schema is one of `schemas`; a document without diagnostics, such as `una core`'s, has
    no error to compare."""
    if code != 3:
        return None
    try:
        doc = json.loads(text)
        if doc["schema"].split("/")[0] not in schemas:
            return None
        if "diagnostics" not in doc:
            return doc if command == "core" else None
        errors = [d for d in doc["diagnostics"] if d["severity"] == "error"]
        if len(errors) != 1 or errors[0]["code"] != "U8001":
            return None
        at = errors[0]["primary"]
        return doc if (at["file"], at["start"]["line"], at["start"]["col"], errors[0]["message"]) == error else None
    except (ValueError, KeyError, TypeError, AttributeError):
        return None


def without(doc, name):
    """`doc` without the fields called `name`, at any depth."""
    if isinstance(doc, dict):
        return {k: without(v, name) for k, v in doc.items() if k != name}
    return [without(v, name) for v in doc] if isinstance(doc, list) else doc


def candidate_problem(asked, found):
    """Why the candidate's results are not what the case and its entry say, or None."""
    for command, (code, _) in found.items():
        if code not in (0, 1):
            return f"`una {command}` ends with exit code {code}"
    code, doc = found["check"]
    try:
        told = sorted((d["code"], d["primary"]["file"], d["primary"]["start"]["line"], d["primary"]["start"]["col"])
                      for d in doc["diagnostics"])
        severities = {d["severity"] for d in doc["diagnostics"]}
    except (KeyError, TypeError):
        return "a diagnostic of `una check` cannot be read"
    if code != (1 if asked.errors else 0) or told != asked.errors or severities - {"error"}:
        return f"the diagnostics of `una check` are not the ones that the case expects: {told}"
    if "obligations" not in found["obligations"][1]:
        counts = None if asked.obligations else {}
    else:
        counts = dict(collections.Counter(o["status"] for o in found["obligations"][1]["obligations"]))
    if counts != asked.obligations:
        return f"the obligations are not the ones that the entry gives: {counts}"
    if "run" in found:
        code, doc = found["run"]
        if code != 0 or doc.get("output") != asked.printed:
            return "the run does not print what the case expects"
    return None


def judge(program, outputs, read, normal):
    """(why the program is INCOMPLETE or None, the results of the previous binary, the
    candidate's). `outputs(which, program, read)` runs the commands with the "previous" or the
    "candidate" binary, where `read` reads a document that ends with exit code 3; `normal` gives the
    results of a command without the volatile fields."""
    asked = program.previous
    if asked.refusal:
        return f"its entry does not cover it: {asked.refusal}", None, None
    before, why = outputs("previous", program, read)
    if why:
        return f"previous: {why}", None, None
    if not any(before[command][0] == 3 for command in program.commands):
        return "the previous release answers, so the entry's internal error is not there", None, None
    after, why = outputs("candidate", program, None)
    why = why or candidate_problem(asked, after)
    if why is None and asked.written:
        other, why = outputs("candidate", asked.written, None)
        for command, field in (("report", "inferred"), ("core", "span")) if why is None else ():
            if without(normal(command, after[command]), field) != without(normal(command, other[command]), field):
                why = f"`una {command}` differs from that of {asked.written.path}"
                break
    return why and f"candidate: {why}", before, after


def named(path, asked):
    """The log's line of such a case."""
    return (f"  {NAMED}{path} (the report and the Core export are " + (
        f"those of {asked.written.path})" if asked.written else "compared with no other program's)"))


def summary(log):
    """What the PASS line says of these cases: their number and names, or nothing."""
    names = [line.split(NAMED, 1)[1].split(" ", 1)[0] for line in log if NAMED in line]
    return f"; {len(names)} with an internal error of the previous release alone: {', '.join(names)}" if names else ""


def self_test(fixture):
    """The exception and its limits, on the repository of fixture.py."""
    f = fixture
    error, core = "U8001 src/main.una 6:1 m", {"exit": 3, "doc": {"schema": "una.core/1", "complete": False}}
    stop, refused = f.errors("U8001 6:1", exit=3), f.errors("U4001 9:3")
    commands = ("check", "obligations", "report", "core")

    def obligations(*statuses, code=0):
        return {"exit": code, "doc": {"schema": "una.obligations/1", "obligations": [
            {"id": str(i), "status": s} for i, s in enumerate(statuses)]}}

    def documents(old=None, new=None, twin=None):
        """The previous binary stops at 6:1 in every command, but for those of `old`; the candidate
        gives `new`, and its default for the rest; `twin` are the documents of `security/w`."""
        found = {c: {"old": core if c == "core" else stop} for c in commands}
        for role, more in (("old", old), ("new", new)):
            for command, value in (more or {}).items():
                found.setdefault(command, {}).pop(role, None)
                if value is not None:
                    found[command][role] = value
        return {"n": found, "w": {c: {"old": v, "new": v} for c, v in (twin or {}).items()}}

    def all_of(value):
        return dict.fromkeys(commands, value)

    def edits(expect=("ok",), line="soundness fix", kind="fix", ref="-", twin=False, more=lambda: None, given=None, **case):
        def make():
            f.case("security/n", expect=list(expect), **case)
            told = {FIELD: error, "obligations": "none", **({WRITTEN: "security/w"} if twin else {}), **(given or {})}
            f.entry("security/n", "0.5", line, kind=kind, ref=ref, **{k: v for k, v in told.items() if v is not None})
            if twin:
                f.case("security/w", body="module m\n-- written\n")
            more()
        return make

    def check(name, verdict, found, make, want=None, unwanted=None):
        f.scenario("previous internal error: " + name, verdict, found, make, want, unwanted)
    expects = ("error U4001 at src/main.una:9:3",)
    named = NAMED + "tests/conformance/security/n "
    check("a case that expects ok is a difference that a `fix` justifies, and the log names it", "PASS",
          documents(), edits(), named)
    check("a case that expects an error and gets it at its place passes", "PASS",
          documents(new=all_of(refused)), edits(expects), "justified: tests/conformance/security/n")
    check("obligations with the statuses that the entry gives pass", "PASS",
          documents(new={"obligations": obligations("proven", "proven")}), edits(given={"obligations": "2 proven"}), named)
    check("a conformance fix whose line says looser passes", "PASS", documents(),
          edits(kind="conformance-fix", ref="spec/29 §5", line="conformance fix, `spec/29 §5`, looser"), named)
    check("a conformance fix whose line is silent on looser fails", "FAIL", documents(),
          edits(kind="conformance-fix", ref="spec/29 §5", line="conformance fix, `spec/29 §5`"), "looser")
    check("`core` of the previous release that answers, as after an error of the solver, passes", "PASS",
          documents(old={"core": None}), edits(), named)

    # The entry.
    check("without the fields the case is INCOMPLETE", "INCOMPLETE", documents(),
          lambda: f.case("security/n"), "previous: ")
    check("a rule 6 line of another kind fails", "FAIL", documents(), edits(line="stricter"), "no rule 6 entry")
    for what, given in (("without a message", {FIELD: "U8001 src/main.una 6:1"}), ("of another code", {FIELD: "U5001 src/main.una 6:1 m"}),
                        ("without the obligations", {"obligations": None}), ("with obligations of no such form", {"obligations": "some"})):
        check(f"an entry {what} stops the gate", "UNREADABLE", documents(), edits(given=given))
    check("the fields in an entry of another kind stop the gate", "UNREADABLE", documents(), edits(kind="stricter", line="stricter"))
    check("an entry whose case the previous release answers is INCOMPLETE", "INCOMPLETE",
          documents(old=all_of(None)), edits(), "the previous release answers")


    def ended():
        with open(os.path.join(f.repo, f.gate.SPEC), encoding="utf-8") as spec:
            text = spec.read()
        f.write(f.gate.SPEC, text.replace("**Edition `0.5` is a preview** ...\n", ""))
    check("a case of an edition that is no preview fails", "FAIL", documents(), edits(more=ended), "is no preview, and only a preview")

    # The case.
    def other_case(path, **case):
        def make():
            f.case(path, **case)
            f.entry(path, "0.5", "soundness fix", kind="fix", ref="-", **{FIELD: error, "obligations": "none"})
        return make
    check("an old case edited so that the previous release stops is INCOMPLETE", "INCOMPLETE", {"k": documents()["n"]},
          other_case("types/k", body=f.BODY + "-- more\n"), "a file under the case's path")
    check("a renamed case is INCOMPLETE", "INCOMPLETE", {"h": documents()["n"]}, other_case("security/h"), "with the same files")

    def example():
        f.write("examples/kept/src/main.una", "-- key: n\nmodule m\n")
        f.entry("examples/kept", "0.5", "soundness fix", kind="fix", ref="-", **{FIELD: error, "obligations": "none"})
    check("a package of examples/ is not covered", "FAIL", documents(), example, "gave no una document: exit 3")
    for what, expect in (("a run-time error", ["error U6003 at src/main.una:6:1"]), ("the internal error", ["error U8001 at src/main.una:6:1"]),
                         ("tier 0 alone", ["tier0-ok"]), ("a test", ["test-pass"])):
        check(f"a case that expects {what} is INCOMPLETE", "INCOMPLETE", documents(), edits(expect), "does not cover it")

    # The previous release.
    for what, old in (("a signal", {"check": {"signal": 6}}), ("no output", {"check": {"raw": "", "exit": 3}}),
                      ("another place", {"check": f.errors("U8001 6:2", exit=3)}), ("another file", {"check": f.errors("U8001 6:1", exit=3, file="src/o.una")}),
                      ("a second error", {"check": f.errors("U8001 6:1", "U2001 7:1", exit=3)}), ("another code", {"check": f.errors("U2001 6:1", exit=3)}),
                      ("another schema", {"core": {"exit": 3, "doc": {"schema": "una.report/1"}}})):
        check(f"{what} of the previous release is INCOMPLETE", "INCOMPLETE", documents(old=old), edits(), "previous: ")
    check("another message of the previous release is INCOMPLETE", "INCOMPLETE", documents(), edits(given={FIELD: error + "n"}), "previous: ")

    # The candidate.
    for what, new in (("an internal error", {"core": core}), ("a signal", {"report": {"signal": 6}}),
                      ("exit code 2", {"report": {"exit": 2, "doc": {"schema": "una.report/1"}}}),
                      ("a wall-clock unknown", {"obligations": {"exit": 1, "doc": {"schema": "una.obligations/1", "obligations": [
                          {"id": "a", "status": "unknown", "reason": "wallclock"}]}}}),
                      ("an error that the case does not expect", all_of(refused))):
        check(f"{what} of the candidate is INCOMPLETE", "INCOMPLETE", documents(new=new), edits(), "candidate: ")
    for what, places in (("at another column", ("U4001 9:4",)), ("of another code", ("U4002 9:3",)), ("too many", ("U4001 9:3", "U4001 9:5")), ("missing", ())):
        check(f"an error of the candidate {what} is INCOMPLETE", "INCOMPLETE", documents(new=all_of(f.errors(*places)) if places else None),
              edits(expects), "are not the ones that the case expects")
    warned = json.loads(json.dumps(refused))
    warned["doc"]["diagnostics"][0]["severity"] = "warning"
    check("a warning of the candidate in place of the error is INCOMPLETE", "INCOMPLETE", documents(new=dict(all_of(refused), check=warned)), edits(expects), "are not the ones that the case expects")
    for what, found, given in (("that is refuted", ("proven", "refuted"), "2 proven"), ("that is missing", ("proven",), "2 proven"),
                               ("that the entry does not give", ("proven",), "none")):
        check(f"an obligation of the candidate {what} is INCOMPLETE", "INCOMPLETE",
              documents(new={"obligations": obligations(*found)}), edits(given={"obligations": given}), "the obligations are not")

    # A run, and the same program written so that the previous release answers it.
    def ran(*lines, code=0):
        return {"exit": code, "doc": {"schema": "una.run/1", "status": "ok", "output": list(lines), "diagnostics": []}}
    stopped = {"run": {"exit": 3, "doc": dict(stop["doc"], schema="una.run/1")}}
    printing = edits(['run-output "a \\"b\\""'], grant="console")
    check("a run that prints the case's lines passes", "PASS", documents(stopped, {"run": ran('a "b"')}), printing, named)
    check("a run that prints another line is INCOMPLETE", "INCOMPLETE", documents(stopped, {"run": ran("b")}), printing, "the run does not print")
    check("a run that fails is INCOMPLETE", "INCOMPLETE", documents(stopped, {"run": ran('a "b"', code=1)}), printing, "the run does not print")

    def report(inferred, label="secret"):
        return {"exit": 0, "doc": {"schema": "una.report/1", "timing": [{"label": label, "inferred": inferred}]}}

    def export(line, name="f"):
        return {"exit": 0, "doc": {"schema": "una.core/1", "name": name, "span": {"start": [line, 1]}}}
    twin, same = {"report": report(False), "core": export(13)}, {"report": report(True), "core": export(14)}
    check("the report and the Core export of the program that `written` names pass, and the log names it", "PASS",
          documents(new=same, twin=twin), edits(twin=True), "those of tests/conformance/security/w")
    check("another report than that of `written` is INCOMPLETE", "INCOMPLETE",
          documents(new=dict(same, report=report(True, "public")), twin=twin), edits(twin=True), "`una report` differs from that of")
    check("another Core export than that of `written` is INCOMPLETE", "INCOMPLETE",
          documents(new=dict(same, core=export(14, "g")), twin=twin), edits(twin=True), "`una core` differs from that of")
    check("a `written` that names no case is INCOMPLETE", "INCOMPLETE", documents(), edits(given={WRITTEN: "security/z"}), "names no other case")
    log = ["x", f"  {NAMED}tests/conformance/security/n (the report)"]
    f.results.append(("previous internal error: the PASS line names each such case, and says nothing without one",
                      summary(log) == "; 1 with an internal error of the previous release alone: tests/conformance/security/n"
                      and summary(["x"]) == "", [summary(log)]))
