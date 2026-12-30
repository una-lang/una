"""The justification `lock-encoding` of the preview gate (ADR 0121, amendment of 2026-12-29, items 2 and 3).

A lock pins the encoding of its package's edition (`spec/12 §9`). When a release gives an edition an
encoding of its own, each release refuses the lock of the other, so neither version of a case can be
compared between the two binaries. An entry names one case and, as `ref`, the candidate's spec rule
that gives the encoding. It has one of two forms:

  a case that the tag has   Its files differ in the name of the encoding of `ita.lock` alone. The gate
                            compares the previous binary on the tag's files with the candidate's on its
                            own: every output is equal but the report's `lock.hash` and the functions of a
                            valid `added-library-function` entry. Each binary refuses the other's lock there, unless it
                            stops at the same errors before.
  a new case                Its lock names the encoding of another edition. The previous binary refuses
                            it with U7009 at the encoding, the candidate's with U5003 there, and with those
                            errors out every output is the same (`same_refusal`), but for the functions of a
                            valid `added-library-function` entry. U7009 is an error of tier 0 and U5003 is not, so
                            `una core` alone may go from exit code 1 and `complete` false to 0 and true.

The gate checks all of it, and reads which edition has which encoding in the candidate's own table,
`Edition::encoding` (crates/una-project/src/manifest.rs). Review judges that the rule says the same in words.

Cost: the lock of the case at both revisions, two files of the specification, and one comparison of
outputs that stage 2 made already.
"""

import collections
import re

import addition
import library

KIND = "lock-encoding"
FIELDS = {}
LOCK = "ita.lock"
# The line of the encoding in the section `solver` of an `ita.lock`.
LINE = re.compile(rb'(?m)^solver\n(?:  [^\n]*\n)*?  encoding "([a-z0-9-]+)"\n')
TABLE = re.compile(r"fn encoding\(self\) -> &'static str \{(.*?)\n    \}", re.DOTALL)
ARM = re.compile(r'((?:Edition::V[0-9]+_[0-9]+[\s|]*)+)=>\s*\{?\s*"([a-z0-9-]+)"\s*[,}]')
UNKNOWN, OTHER = "U7009", "U5003"  # an encoding that no edition has, and one of another edition


def encoding(data):
    """(the encoding that a lock pins, its line, the lock without that name), or None."""
    found = list(LINE.finditer(data or b""))
    if len(found) != 1:
        return None
    m = found[0]
    return m[1].decode(), data.count(b"\n", 0, m.start(1)) + 1, data[:m.start(1)] + data[m.end(1):]


def table(gate, tree):
    """The encoding of each edition in the tree's code, or None when an arm does not read."""
    body = TABLE.search(tree.text(gate.MANIFEST, required=False) or "")
    arms = ARM.findall(body[1]) if body else []
    if not arms or body[1].count("=>") != len(arms):
        return None
    return {edition.replace("_", "."): name for names, name in arms for edition in re.findall(r"V([0-9]+_[0-9]+)", names)}


def own(gate, ctx, name, mine):
    """Why the candidate's table does not give `name` to this edition (`mine`), or to others alone, or None."""
    names = table(gate, ctx.cand)
    if names is None or ctx.edition not in names:
        return "`Edition::encoding` of the candidate does not read"
    if (names[ctx.edition] == name) != mine or name not in names.values():
        return f"the candidate's code gives edition {ctx.edition} the encoding `{names[ctx.edition]}`" + (
            "" if name in names.values() else f", and `{name}` to none")
    return None


def rule(gate, ctx, name):
    """Why `ref` is not a rule that gives the encoding `name` in the window, or None."""
    ref = ctx.entry["ref"]
    problem = gate.spec_rule(ctx.cand, ref)
    if problem:
        return problem
    text = addition.rule_text(gate, ctx.cand, ref)[1]
    if f"`{name}`" not in text:
        return f"{ref} of the candidate does not name `{name}`"
    if gate.spec_rule(ctx.base, ref) is None and name in addition.rule_text(gate, ctx.base, ref)[1]:
        return f"{ctx.base_rev} has `{name}` in {ref} already"
    records = sorted(set(addition.RECORD.findall(text)))
    if not records or all(addition.unaccepted(ctx.cand, record) for record in records):
        return f"{ref} of the candidate names no accepted record"
    return None


def at_encoding(places, code, line):
    """The errors of a binary at the encoding of the lock with this code, and the others."""
    here = [p for p in places if p[0] == code and p[1].startswith(f"{LOCK} {line}:")]
    return here, collections.Counter(places) - collections.Counter(here)


def without_hash(outputs):
    """The outputs without the report's `lock.hash`."""
    report = outputs.get("report")
    doc = report.get("output") if isinstance(report, dict) else None
    if not isinstance(doc, dict) or not isinstance(doc.get("lock"), dict):
        return outputs
    lock = {k: v for k, v in doc["lock"].items() if k != "hash"}
    return dict(outputs, report=dict(report, output=dict(doc, lock=lock)))


def files_problem(gate, ctx, was, now):
    """(why the case's two versions differ in more than the encoding, or None; the names of both
    encodings and the line)."""
    if now is None or was.expect != now.expect:
        return "the case is gone or moved, or its expectations changed", None
    a, b = dict(was.files), dict(now.files)
    if a.keys() != b.keys() or [n for n in a if a[n] != b[n]] != [LOCK]:
        return f"its files differ in more than its {LOCK}", None
    old, new = (encoding(tree.read(gate.file_path(case, LOCK))) for tree, case in ((ctx.base, was), (ctx.cand, now)))
    if old is None or new is None or old[2] != new[2] or old[0] == new[0]:
        return f"its {LOCK} differs in more than the name of the encoding", None
    return None, (old[0], new[0], new[1])


def same_results(gate, versions, functions):
    """(why the results of the two releases differ, each on its own lock, or None; what was taken
    out of the candidate's library)."""
    before, after = versions["base"]["base"], versions["candidate"]["candidate"]
    if before.keys() != after.keys():
        return "the two versions do not call for the same commands", ()
    core, taken = library.take_out(before["core"], after["core"], functions)
    where = gate.stable.differing(without_hash(before), without_hash(dict(after, core=core)))
    if where:
        return f"with each release on its own lock, `una {where[0]}` differs at {where[1]}", ()
    return None, taken


def without_refusal(outputs, code, line):
    """The outputs without the error of the lock's encoding, which each command that checks reports."""
    def other(d):
        at = d["primary"] if isinstance(d["primary"], dict) else {}
        return (d["code"], at.get("file"), (at.get("start") or {}).get("line")) != (code, LOCK, line)
    found = {}
    for command, result in outputs.items():
        doc = result["output"]
        if isinstance(doc, dict) and isinstance(doc.get("diagnostics"), list):
            result = dict(result, output=dict(doc, diagnostics=[d for d in doc["diagnostics"] if other(d)]))
        found[command] = result
    return found


def same_refusal(gate, sides, line, functions):
    """(why the outputs of the two releases on a new case differ in more than the refusal of its lock, or None;
    what was taken out of the candidate's library)."""
    before, after = (without_refusal(sides[side], code, line) for side, code in (("base", UNKNOWN), ("candidate", OTHER)))
    core, taken = library.take_out(before["core"], after["core"], functions)
    state = [(c["exit"], c["output"].get("complete") if isinstance(c["output"], dict) else None) for c in (before["core"], core)]
    if state == [(1, False), (0, True)]:
        core = dict(core, exit=1, output=dict(core["output"], complete=False))
    where = gate.stable.differing(before, dict(after, core=core))
    return (f"the refusal of the lock aside, `una {where[0]}` differs at {where[1]}", ()) if where else (None, taken)


def refusals(versions, line):
    """Why the releases do not refuse each other's lock at the encoding, or None."""
    old, new = (versions[side]["places"] for side in ("base", "candidate"))
    here, _ = at_encoding(old["candidate"], OTHER, line)
    # A binary reads the lock's encoding after the errors of tier 0 and before any proof (U5xxx).
    earlier = old["base"] and old["candidate"] == old["base"] and not any(code.startswith("U5") for code, _ in old["base"])
    if not earlier and (len(here) != 1 or len(old["candidate"]) != 1):
        return f"the candidate does not refuse the tag's lock with one {OTHER} at its encoding, nor stop at the tag's errors before it"
    here, rest = at_encoding(new["base"], UNKNOWN, line)
    if len(here) != 1 or rest - collections.Counter(new["candidate"]):
        return f"the previous release does not refuse the candidate's lock with one {UNKNOWN} at its encoding"
    return None


def kept(gate, ctx, was, now, versions, functions):
    """The first form: (why the entry does not hold, or None; the lines to log; what was taken out)."""
    problem, names = files_problem(gate, ctx, was, now)
    if problem is None and ctx.edition in gate.EDITIONS:
        problem = f"edition {ctx.edition} keeps the encoding of its locks: this covers edition 0.6 and later"
    problem = problem or own(gate, ctx, names[1], True) or rule(gate, ctx, names[1])
    if problem or versions is None:  # stage 1 alone
        return problem, [], ()
    if versions.keys() != {"base", "candidate"}:
        return "stage 2 did not run both versions of the case", [], ()
    problem, taken = same_results(gate, versions, functions)
    problem = problem or refusals(versions, names[2])
    if problem:
        return problem, [], ()
    doc = versions["candidate"]["candidate"]["obligations"]["output"]
    return None, [f"lock encoding: `{names[0]}` is `{names[1]}`, and {len(doc.get('obligations') or [])} obligations and every "
                  "other output are the same"], taken


def fresh(gate, ctx, now, versions, functions):
    """The second form, as `kept`: a new case, refused by both releases."""
    prefix = f"{gate.CONFORMANCE}/{ctx.path}"
    if any(p == prefix or p.startswith(prefix + "/") for p in ctx.base.blobs):
        return f"{ctx.base_rev} has a file under this path, and the case is not of its edition there", [], ()
    found = encoding(ctx.cand.read(gate.file_path(now, LOCK)))
    if found is None:
        return f"its {LOCK} pins no encoding that reads", [], ()
    problem = own(gate, ctx, found[0], False) or rule(gate, ctx, found[0])
    if problem:
        return problem, [], ()
    places = (versions or {}).get("candidate", {}).get("places")
    if places is None:
        return "stage 2 did not run the case", [], ()
    (old, rest), (new, others) = (at_encoding(places[side], code, found[1])
                                  for side, code in (("base", UNKNOWN), ("candidate", OTHER)))
    if len(old) != 1 or len(new) != 1 or old[0][1] != new[0][1]:
        return f"the two releases do not refuse the lock at its encoding, with {UNKNOWN} and {OTHER}", [], ()
    if rest != others:
        return "another error differs too", [], ()
    problem, taken = same_refusal(gate, versions["candidate"], found[1], functions)
    if problem:
        return problem, [], ()
    return None, [f"lock encoding: both releases refuse `{found[0]}` at {new[0][1]}, {UNKNOWN} before and {OTHER} now, "
                  "and every other output is the same"], taken


def judge(gate, ctx, change, versions, functions):
    """(why the entry does not hold, or None; the lines to log; what was taken out of the library).
    `change` is what stage 1 found, or None, and `versions` maps a revision to the outputs of both binaries on
    the case's version there, or is None without stage 2."""
    if change is not None:
        return kept(gate, ctx, change[1], change[2], versions, functions)
    if ctx.path in ctx.old or ctx.path not in ctx.new:
        return "the case is neither one whose lock changed nor a new one", [], ()
    return fresh(gate, ctx, ctx.new[ctx.path], versions, functions)


def self_test(fixture):
    """The conformance of the amendment for this kind, on the repository of fixture.py with a tag of its own."""
    f, gate, tag = fixture, fixture.gate, "v0.5.8"
    lock = 'lock 1\n\nsolver\n  encoding "una-smt-1"\n  name "z3"\n  version "5.1.0"\n  steps 5\n  seed 0\n'
    spec, says = "docs/spec/12-verification.md", "Edition `0.6` (ADR 0114 rule 6) has `una-smt-2`.\n"
    head = "## 9. The lock\n\nThe encoding is `una-smt-1`.\n"
    where, line = f"{gate.CONFORMANCE}/types/e/{LOCK}", "lock encoding, `spec/12 §9`"
    f.git("checkout", "-q", "-f", "-B", "s", "v0.5.7")
    f.git("clean", "-q", "-fdx")
    f.case("types/e", edition="0.6", grant="console")
    f.write(where, lock)
    f.write(spec, head)
    with open(f"{f.repo}/{gate.MANIFEST}", encoding="utf-8") as file:
        manifest = file.read()

    def code(old="Edition::V0_4 | Edition::V0_5", new="Edition::V0_6", name="una-smt-2"):
        f.write(gate.MANIFEST, manifest + "\nimpl Edition {\n    pub fn encoding(self) -> &'static str {\n        match self {\n"
                f"            Edition::V0_3 | {old} => {{\n                \"una-smt-1\"\n            }}\n            {new} => \"{name}\",\n"
                "        }\n    }\n}\n")
    code()
    f.git("add", "-A")
    f.git("commit", "-q", "-m", "locks")
    f.git("tag", tag)
    f.case("types/g", edition="0.5")
    f.write(where.replace("/e/", "/g/"), lock)
    f.git("add", "-A")
    f.git("commit", "-q", "-m", "a lock of edition 0.5")
    f.git("tag", "v0.5.9")
    second = lock.replace("smt-1", "smt-2")

    def relocked(text=second, path="types/e", edition="0.6", ref="spec/12 §9", line=line, rule=says, then=None):
        def edits():
            f.write(f"{gate.CONFORMANCE}/{path}/{LOCK}", text)
            f.write(spec, head + rule)
            f.entry(path, edition, line=line, kind=KIND, ref=ref)
            if then:
                then()
        return edits

    def check(name, verdict, documents, edits=None, want=None, stages=2, base=tag, **codes):
        documents = {"--version": "editions: 0.3, 0.4, 0.5, 0.6", "--encoding": {"old": "una-smt-1", "new": "una-smt-2", **codes}, **documents}
        f.scenario("lock encoding: " + name, verdict, documents, lambda: (f.git("reset", "-q", "--hard", base), (edits or relocked())()),
                   want, base=base, stages=stages)

    def proofs(*statuses):
        return {"schema": "una.obligations/1", "obligations": [{"id": str(i), "kind": "refinement", "status": s} for i, s in enumerate(statuses)]}

    def report(**lock_):
        return {"schema": "una.report/3", "lock": {"solver_version": "5.1.0", "hash": "1", **lock_}}

    def sides(command, old, new):
        return {"e": {command: {"old": old, "new": new}}}
    run = {"schema": "una.run/1", "status": "ok", "output": ["x"], "trace": [{"op": "print"}]}
    core = {"schema": library.SCHEMA, "modules": [], "library": []}
    check("the name of the encoding alone passes, and its obligations are counted", "PASS", {"e": {"obligations": {
        "old": proofs("proven", "unknown"), "new": proofs("proven", "unknown")}}}, want="and 2 obligations and every other output are the same")
    check("the report's `lock.hash` may differ", "PASS", sides("report", report(), report(hash="2")))
    check("with no entry it fails", "FAIL", {}, lambda: f.write(where, second), "no justification")
    for name, documents in (
            ("another status of an obligation", sides("obligations", proofs("proven"), proofs("unknown"))),
            ("an obligation less", sides("obligations", proofs("proven", "proven"), proofs("proven"))),
            ("another line that a run prints", sides("run", run, dict(run, output=["y"]))),
            ("another event of a trace", sides("run", run, dict(run, trace=[]))),
            ("another field of the report", sides("report", report(), report(solver_version="5.2.0"))),
            ("another Core export", sides("core", core, dict(core, modules=["x"]))),
            ("an error more", sides("check", f.errors(), f.errors("U2001 9:3"))),
            ("the place of an error", sides("check", f.errors("U2001 9:3"), f.errors("U2001 9:5")))):
        check(f"{name} fails", "FAIL", documents, want="with each release on its own lock")
    for name, text in (("the solver's version", second.replace("5.1.0", "5.2.0")), ("the steps", second.replace("steps 5", "steps 6")),
                       ("the seed", second.replace("seed 0", "seed 1")), ("a comment", second + "-- x\n")):
        check(f"{name} in the lock too fails", "FAIL", {}, relocked(text), "in more than the name of the encoding")
    check("a source that changes too fails", "FAIL", {}, relocked(then=lambda: f.case(
        "types/e", edition="0.6", grant="console", body="module m\n\npub x: Int = 1\n")), "in more than its ita.lock")
    check("an expectation that changes too fails", "FAIL", {}, relocked(then=lambda: f.case("types/e", edition="0.6")), "its expectations changed")
    check("a candidate that accepts the old lock fails", "FAIL", {}, want="does not refuse the tag's lock", new="una-smt")
    check("a previous release that accepts the new lock fails", "FAIL", {}, want="does not refuse the candidate's lock", old="una-smt")
    check("a rule that does not name the encoding fails", "FAIL", {}, relocked(rule="Another rule (ADR 0114).\n"), "does not name `una-smt-2`")
    check("a rule that names no accepted record fails", "FAIL", {}, relocked(rule=says.replace(" (ADR 0114 rule 6)", "")), "no accepted record")
    check("an encoding that the code gives to another edition fails", "FAIL", {}, relocked(then=lambda: code(
        "Edition::V0_4 | Edition::V0_6", "Edition::V0_5")), "gives edition 0.6 the encoding `una-smt-1`")
    check("a table of encodings that does not read fails", "FAIL", {}, relocked(then=lambda: code(new="_")), "does not read")
    check("a line that says another kind fails", "FAIL", {}, relocked(line="stricter, `spec/12 §9`"), "no rule 6 entry")
    check("a line that names another rule fails", "FAIL", {}, relocked(line="lock encoding, `spec/12 §8`"), "no rule 6 entry")
    check("edition 0.5 keeps the encoding of its locks", "FAIL", {}, relocked(path="types/g", edition="0.5"), "keeps the encoding", base="v0.5.9")
    check("a stable edition has none", "FAIL", {}, relocked(then=lambda: f.stable("0.6")), "is not a preview")
    check("stage 1 alone checks the files", "FAIL", {}, relocked(second.replace("seed 0", "seed 1")), "in more than the name", stages=1)

    def fresh(edition="0.5", text=second, more=()):
        def then():
            f.case("types/n", edition=edition, expect=[f"error U5003 at {LOCK}:4:12", *more])
        return relocked(text, "types/n", edition, then=lambda: (then(), f.write(f"{gate.CONFORMANCE}/types/n/{LOCK}", text)))
    refused = {"--encoding": {"old": "una-smt-1", "new": "una-smt-1"}}
    check("a new case with the encoding of another edition passes, refused by both", "PASS", refused, fresh(), "U7009 before and U5003 now")
    check("a new case that the candidate accepts fails", "FAIL", {}, fresh(), "do not refuse the lock at its encoding")
    check("a new case that the previous release accepts fails", "FAIL", {"--encoding": {"old": "una-smt-2", "new": "una-smt-1"}}, fresh(),
          "do not refuse the lock at its encoding")
    check("a new case whose encoding the code gives to its own edition fails", "FAIL", refused, lambda: (fresh()(), code(
        "Edition::V0_4", "Edition::V0_5 | Edition::V0_6")), "gives edition 0.5 the encoding `una-smt-2`")
    check("a new case whose encoding the code gives to no edition fails", "FAIL", refused, lambda: (fresh()(), code(name="una-smt-3")), "to none")

    def at(code, line, *more):
        places = [(code, LOCK, line, 12), *more]
        return {"exit": 1, "doc": {"schema": "una.diagnostics/1", "diagnostics": [
            {"code": c, "severity": "error", "message": "m", "primary": {"file": file, "start": {"line": n, "col": col}}}
            for c, file, n, col in places]}}
    anyone, other = {"--encoding": {"old": "una-smt-", "new": "una-smt-"}}, ("U2001", "src/main.una", 9, 3)
    for name, new in (("at another line", at(OTHER, 6)), ("with another code", at("U5001", 4)), ("with one error more", at(OTHER, 4, other))):
        check(f"a new case that the candidate refuses {name} fails", "FAIL", {**anyone, "n": {"check": {"old": at(UNKNOWN, 4), "new": new}}},
              fresh(), "another error differs too" if "more" in name else "do not refuse the lock at its encoding")

    def refusing(command, old, new, exits=(1, 1)):
        """The refusal by both releases, with these documents of one more command, each with its own error of the lock."""
        check_ = {"old": at(UNKNOWN, 4), "new": at(OTHER, 4)}
        return {**anyone, "n": {"check": check_, command: {side: {"exit": code, "doc": dict(doc, diagnostics=check_[side]["doc"]["diagnostics"])
                                                                  if command != "core" else doc}
                                                           for side, doc, code in zip(("old", "new"), (old, new), exits)}}}
    whole = dict(core, complete=True)
    for name, documents, why in (
            ("that differs in nothing else", refusing("report", report(), report()), None),
            ("whose Core export is complete now", refusing("core", dict(core, complete=False), whole, (1, 0)), None),
            ("whose report differs", refusing("report", report(), report(proven=1)), "`una report` differs"),
            ("whose Core export differs", refusing("core", dict(core, complete=False), dict(whole, modules=["x"]), (1, 0)), "`una core` differs"),
            ("whose Core export is no longer complete", refusing("core", whole, dict(core, complete=False), (0, 1)), "`una core` differs")):
        check(f"a new case that both refuse, {name}, {'fails' if why else 'passes'}", "FAIL" if why else "PASS", documents, fresh(),
              f"the refusal of the lock aside, {why}" if why else "U7009 before and U5003 now")

    # A function that the candidate adds to the library: a lock's entry passes only with a valid entry for it.
    def added(entry, rule=1):
        def then():
            f.write(f.NUMERICS, f.NUMERICS_AFTER.replace("1. **Order.** A rule.", "1. **Order.** `b`."))
            f.write(gate.LEDGER, 'pub static LEDGER: [Entry; 1] = [\n    Entry {\n        edition: Edition::V0_5,\n        record: "ADR 0114",\n'
                                 '        spec: "spec/29 §5",\n        prelude: &["b"],\n    },\n];\n')
            if entry:
                f.entry("*", "0.6", line=f"added library function, `spec/29 §5 rule {rule}`", kind=library.KIND,
                        ref=f"spec/29 §5 rule {rule}", functions=["prelude.b"])
                with open(f"{f.repo}/changelog.d/7-x.md", encoding="utf-8") as file:  # beside the line of the lock's entry
                    f.write("changelog.d/7-y.md", file.read())
                f.write("changelog.d/7-x.md", f"- **x** (#7, a change of the edition `0.6` preview; kind: {line})\n")
        return relocked(then=then)

    def lists(*names):
        return dict(core, library=[{"path": {"module": "prelude", "name": n}} for n in names])
    grew = sides("core", lists("a"), lists("a", "b"))
    check("an added function with a valid entry of its own passes", "PASS", grew, added(True), "`prelude.b` after `prelude.a`")
    check("an added function with no entry fails", "FAIL", grew, added(False), "with each release on its own lock, `una core` differs")
    check("an added function with an entry that is not valid fails", "FAIL", grew, added(True, 2),
          "with each release on its own lock, `una core` differs")
    check("a new case of edition 0.3 fails", "FAIL", refused, fresh("0.3"), "edition 0.3 allows only")

    def unit(name, ok, detail=""):
        if not gate.parts.skips(f.results, "lock encoding: " + name):
            f.results.append(("lock encoding: " + name, ok, detail))
    own, early = ("U5003", f"{LOCK} 4:12"), ("U1002", "src/m.una 3:5")
    old = ("U7009", f"{LOCK} 4:12")

    def refusal(on_old, by_new, on_new, by_old):
        """`refusals`, for the errors of each release on its own lock and on the other's."""
        return refusals({"base": {"places": {"base": on_old, "candidate": by_new}}, "candidate": {"places": {"base": by_old, "candidate": on_new}}}, 4)
    for name, errors, good in (
            ("a program that both stop at an earlier error", ([early], [early], [early], [early, old]), True),
            ("a proof error is no earlier error", ([("U5001", "a.una 1:1")],) * 3 + ([old],), False),
            ("an accepted program that the candidate still accepts", ([], [], [], [old]), False),
            ("the refusal at another line", ([], [("U5003", f"{LOCK} 6:3")], [], [old]), False),
            ("another error beside the refusal", ([], [own, early], [], [old]), False),
            ("an error of the previous release that the candidate has not", ([], [own], [], [old, early]), False)):
        why = refusal(*errors)
        unit(f"{name}: {'covered' if good else 'not covered'}", (why is None) == good, why)
    for name, text in (("no section `solver`", "lock 1\n"), ("two sections", lock + lock), ("the key elsewhere", lock.replace("solver\n", "other\n"))):
        unit(f"a lock with {name} pins no encoding", encoding(text.encode()) is None)
