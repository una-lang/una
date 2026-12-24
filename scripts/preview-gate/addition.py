"""The justification `addition` of the preview gate (ADR 0121, amendment of 2026-12-23, item 1).

A construct that the previous release does not implement makes a new conformance case behave
differently: `una` of that release refuses the program, and the candidate accepts it or refuses it
with other errors. An entry of tests/conformance/preview-changes.toml of this kind has two more
fields:

  quotes   the sentences of the specification at the previous release's tag that say of the
           construct that it is not implemented yet; each is there once, whole (`sentence`), in
           the file of `ref`, and no file of the candidate's specification has it. Without the
           field, that file at the tag must have no rule `ref`
  permits  edition 0.3 alone: the sentence of `spec/13 §7` at the tag that lets a later release
           accept the construct in that edition

The gate checks items (a), (b), (d), (e), (g), (h) and, of (c), that `ref` is a rule of the
candidate that names an accepted record of docs/adr, and the quotes. An addition covers a
program that the candidate accepts or refuses with other errors: one whose errors are all still
there is not covered. It prints each quote, and each error that the previous binary reports and
the candidate's does not. Review judges that the rule defines the form the case uses, that a
quote speaks of it, that no other rule of the tag defines it, that `permits` covers it, and (f):
the form aside, the program keeps every refusal of the rules before the feature.

Cost: the specification of the candidate, and the file of `ref` and `spec/13` at the tag, per entry.
"""

import collections
import re
import tomllib

FIELDS = {"quotes": list, "permits": str}
RECORD = re.compile(r"\bADR ([0-9]{4})\b")
STATUS = re.compile(r"^- Status: *[*_]*(.*)$", re.MULTILINE)
# What a case may hold (item (e)): `console`, or no grant at all.
GRANTS = {"console", "run: grants none"}


def quotes_of(entry):
    """The entry's `quotes`, or none."""
    return entry.get("quotes", ())


def rule_text(gate, tree, ref):
    """The text of the spec rule `ref`, up to the next rule or section."""
    m = gate.SPEC_RULE.fullmatch(ref)
    path = next(p for p in tree.blobs if p.startswith(f"docs/spec/{m[1]}-") and p.endswith(".md"))
    text = tree.text(path)
    start = re.search(rf"^## {m[2]}\.", text, re.MULTILINE).end()
    end = re.compile(r"^## ", re.MULTILINE).search(text, start)
    section = text[start:end.start() if end else len(text)]
    if m[3] is None:
        return path, section
    start = re.search(rf"^{m[3]}\. ", section, re.MULTILINE).start()
    end = re.compile(r"^[0-9]+\. ", re.MULTILINE).search(section, start + 1)
    return path, section[start:end.start() if end else len(section)]


def plain(text):
    """The text with one paragraph a line: every other run of blanks and line ends is one blank."""
    return "\n".join(" ".join(p.split()) for p in re.split(r"\n[ \t]*\n", text.strip()))


def sentence(text, quote):
    """Whether `quote` is once in `text`, as a sentence or a clause of one and never a fragment: it
    has five words or more, starts where a paragraph, a sentence, a clause or a list item does, and
    ends where one does. Both are read by `plain`."""
    text, quote = plain(text), plain(quote)
    if len(quote.split()) < 5 or text.count(quote) != 1:
        return False
    before, _, after = text.partition(quote)
    return (not before or bool(re.search(r"(?:[.;:)*-] |\n)\Z", before))) and \
        (not after or quote[-1] in ".;:" or bool(re.match(r"[.,;:\n]| \(", after)))


def unaccepted(cand, record):
    """Why a record that the rule names is not an accepted one of the candidate, or None."""
    files = [p for p in cand.blobs if p.startswith(f"docs/adr/{record}-") and p.endswith(".md")]
    status = STATUS.search(cand.text(files[0])) if len(files) == 1 else None
    if status is None:
        return f"ADR {record} has no single file of docs/adr with a Status line"
    return None if status[1].startswith("Accepted") else f"ADR {record} is not accepted: its status is {status[1][:60]!r}"


def specification(gate, base, cand, base_rev, e, edition):
    """Items (c) and (g): why the entry's rule, quotes or permission do not hold, or None."""
    ref = e["ref"]
    problem = gate.spec_rule(cand, ref)
    if problem:
        return problem
    path, text = rule_text(gate, cand, ref)
    named = sorted(set(RECORD.findall(text)))
    if not named:
        return f"{ref} of the candidate names no record of docs/adr"
    problems = [unaccepted(cand, record) for record in named]
    if all(problems):
        return f"{ref} of the candidate names no accepted record: {'; '.join(problems)} (item (c))"
    before = base.text(path, required=False) or ""
    quotes = quotes_of(e)
    after = {p: plain(cand.text(p)) for p in sorted(cand.blobs)
             if quotes and p.startswith("docs/spec/") and p.endswith(".md")}
    if not quotes and gate.spec_rule(base, ref) is None:
        return (f"{base_rev} has {ref} already, and the entry quotes no sentence there that says the "
                "construct is not implemented yet")
    for quote in quotes:
        if not sentence(before, quote):
            return f"the quote is not a sentence that is once in {path} at {base_rev}: {quote!r}"
        for place, now in after.items():
            if plain(quote) in now:
                return f"the candidate's {place} still has the quoted sentence: {quote!r}"
    if edition == "0.3":
        text = base.text(gate.SPEC)
        head = re.search(r"^## 7\.", text, re.MULTILINE)
        end = re.compile(r"^## ", re.MULTILINE).search(text, head.end()) if head else None
        section = text[head.end():end.start() if end else len(text)] if head else ""
        if not sentence(section, e.get("permits", "")):
            return f"edition 0.3: `permits` is not a sentence of spec/13 §7 at {base_rev} (item (g))"
    elif "permits" in e:
        return "`permits` is a field of edition 0.3 alone"
    return None


def authority(gate, tree, case):
    """Item (e): what the case holds beyond `console`, or an empty set. Every manifest of the
    case counts, a dependency's too; a `una.toml` with a table or a key not known here counts.
    `profile` and `max_memory` give no authority, label or trust, and do not."""
    found = {m.group(1) for line in case.expect[0] for m in [gate.GRANT_LINE.fullmatch(line)] if m}
    for name, _ in case.files:
        if name.split("/")[-1] == "ita.una":
            found |= gate.manifest_grants(tree.text(gate.file_path(case, name)), None)
        elif name.split("/")[-1] == "una.toml":
            doc = tomllib.loads(tree.text(gate.file_path(case, name)))
            run = doc.get("run", {})
            found |= set(run.get("grants", ()))
            found |= {f"una.toml: {k}" for k in set(doc) - {"package", "run"}}
            found |= {f"una.toml: package.{k}" for k in set(doc.get("package", {})) - {"name", "version", "edition", "profile"}}
            found |= {f"una.toml: run.{k}" for k in set(run) - {"entry", "grants", "max_memory"}}
    return found - GRANTS


def change(gate, ctx, was, now):
    """Stage 1: a case that the previous release has is never an addition (item (b))."""
    return f"{ctx.base_rev} has this case: an addition is a new case (item (b))", []


def difference(gate, ctx, program, detail):
    """Stage 2: (why the entry does not hold, or None; the lines to log)."""
    prefix = f"{gate.CONFORMANCE}/{ctx.path}"
    if ctx.path not in ctx.new:
        return "not a conformance case of the candidate (item (b))", []
    if any(p == prefix or p.startswith(prefix + "/") for p in ctx.base.blobs):
        return f"{ctx.base_rev} has a file under this path (item (b))", []
    if not detail["places"]["base"]:
        return "the previous binary does not refuse the program (item (a))", []
    gone = collections.Counter(detail["places"]["base"]) - collections.Counter(detail["places"]["candidate"])
    if not gone:
        return "the candidate still reports every error of the previous binary, so nothing was added that it reads", []
    held = authority(gate, ctx.cand, ctx.new[ctx.path])
    if held:
        return f"the case holds {', '.join(sorted(held))}: an addition holds no grant but `console` (item (e))", []
    problem = specification(gate, ctx.base, ctx.cand, ctx.base_rev, ctx.entry, ctx.edition)
    if problem:
        return problem, []
    notes = [f"addition: {ctx.base_rev} says, for review (item (c)): {quote}" for quote in quotes_of(ctx.entry)]
    notes += [f"addition: only the previous binary reports {code} at {where}, for review (item (f))"
             for code, where in sorted(gone.elements())]
    if not ctx.entry.get("quotes"):
        notes.append(f"addition: no sentence quoted; {ctx.base_rev} has no {ctx.entry['ref']}, and review "
                     "checks that no other rule there defines the construct (item (c))")
    return None, notes


def self_test(fixture):
    """The conformance of the amendment for this kind, on the repository of fixture.py."""
    f = fixture
    refuses, ok, other = f.errors("U0101 6:9"), f.errors(), f.errors("U2001 7:1")

    def new(entry=None, spec=True, edition="0.5", grant="", manifest="", line="addition", path="types/n", **more):
        def edits():
            f.case(path, edition=edition, grant=grant, manifest=manifest)
            if spec:
                f.write(f.NUMERICS, f.NUMERICS_AFTER)
            fields = dict({"kind": "addition", "ref": "spec/29 §5 rule 7", "quotes": [f.QUOTE]}, **(entry or {}))
            if edition == "0.3":
                fields.setdefault("permits", f.PERMITS)
            f.entry(path, edition, line=line, **fields)
            if more.get("then"):
                more["then"]()
        return edits
    was = {"n": {"check": {"old": refuses}}}

    def check(name, verdict, edits, documents=was, want=None, served=None):
        if served:
            documents = dict(documents, **{"--version": f"editions: 0.3, 0.4, 0.5, {served}"})
        f.scenario("addition: " + name, verdict, documents, edits, want)
    check("a new case that the candidate accepts passes, and the lost error is printed", "PASS", new(),
          want="only the previous binary reports U0101 at src/main.una 6:9")
    check("a new case that the candidate refuses with other errors passes", "PASS", new(),
          {"n": {"check": {"old": refuses, "new": other}}})
    check("a case that the tag has fails", "FAIL",
          lambda: (new()(), f.entry("types/h", "0.5", kind="addition", ref="spec/29 §5 rule 7", quotes=[f.QUOTE])),
          {"h": {"check": {"old": refuses}}})
    check("a program that the previous release accepts fails", "FAIL", new(), {"n": {"check": {"new": other}}})
    check("a rule that the tag lacks needs no quote, and the log says what review checks", "PASS",
          new({"quotes": [], "ref": "spec/29 §5 rule 7"}), want="no sentence quoted")
    check("a rule that the tag has already, with no quote, fails", "FAIL",
          new({"quotes": [], "ref": "spec/29 §5 rule 2"}), want="has spec/29 §5 rule 2 already")
    check("a quote that the tag does not have fails", "FAIL", new({"quotes": ["No such sentence."]}))
    check("a quote that the candidate still has fails", "FAIL",
          new(then=lambda: f.write(f.NUMERICS, f.NUMERICS_AFTER + f.QUOTE + "\n")))
    check("a rule that the candidate lacks fails", "FAIL", new({"ref": "spec/29 §5 rule 99"}))
    check("a rule that names no record fails", "FAIL", new({"ref": "spec/29 §5 rule 1"}), want="names no record")
    check("the quote is printed for review", "PASS", new(), want="for review (item (c)): " + f.QUOTE)
    check("a quote that the tag has twice fails", "FAIL", new({"ref": "spec/29 §5 rule 7", "quotes": [f.TWICE]}), want="once")
    check("a fragment of the sentence fails", "FAIL", new({"quotes": ["float bounds are syntax errors until"]}), want="once")
    check("the end of the sentence alone fails", "FAIL", new({"quotes": ["errors until a later step."]}), want="once")
    check("a whole sentence of two words fails", "FAIL", new({"quotes": ["Two words."]}), want="once")
    check("one word fails", "FAIL", new({"quotes": ["errors"]}), want="once")
    check("one letter as `permits` fails", "FAIL", new({"permits": "A"}, edition="0.3"), want="item (g)")
    check("the start of the sentence as `permits` fails", "FAIL",
          new({"permits": "A later release may also accept"}, edition="0.3"), want="item (g)")
    check("no `permits` in edition 0.3 fails", "FAIL", new({"permits": ""}, edition="0.3"), want="item (g)")
    check("`permits` in another edition fails", "FAIL", new({"permits": f.PERMITS}), want="edition 0.3 alone")
    check("a quote that moved to another file of the specification fails", "FAIL",
          new(then=lambda: f.write("docs/spec/02-types.md", "## 1. T\n\n" + f.QUOTE.replace(" are", "\nare") + "\n")),
          want="docs/spec/02-types.md still has")
    record = "docs/adr/0114-ranges.md"
    check("a rule that names a proposed record fails", "FAIL",
          new(then=lambda: f.write(record, "# Ranges\n\n- Status: Proposed\n")), want="is not accepted")
    check("a rule that names the accepted record and one that it superseded passes", "PASS", new(then=lambda: (
        f.write(f.NUMERICS, f.NUMERICS_AFTER.replace("ADR 0114", "ADR 0113, ADR 0114")),
        f.write("docs/adr/0113-old.md", "# Old\n\n- Status: Superseded by ADR 0114\n"))))
    check("a status in bold is read", "PASS",
          new(then=lambda: f.write(record, "# Ranges\n\n- Status: **Accepted by the Owner**\n")))
    check("a proposed record whose status is in bold fails", "FAIL",
          new(then=lambda: f.write(record, "# Ranges\n\n- Status: **Proposed**, to be Accepted\n")), want="is not accepted")
    check("a rule that names a record with no file fails", "FAIL",
          new(then=lambda: f.git("rm", "-qf", record)), want="has no single file")
    check("an addition in an edition that is stable at the candidate fails", "FAIL",
          new(edition="0.6", then=lambda: f.stable("0.6")), want="is not a preview", served="0.6")
    check("one that only the specification calls stable fails", "FAIL",
          new(edition="0.6", then=lambda: f.stable("0.6", code=False)), want="is not a preview", served="0.6")
    check("one that only the code calls stable fails", "FAIL",
          new(edition="0.6", then=lambda: f.stable("0.6", spec=False)), want="is not a preview", served="0.6")
    check("one in a later preview edition passes", "PASS", new(edition="0.6"), served="0.6")
    check("the same errors with another report fail", "FAIL", new(), {"n": {
        "check": {"old": refuses, "new": refuses}, "report": {"new": {"schema": "una.report/3", "proven": 1}}}}, "still reports")
    check("an error added beside those of the previous release fails", "FAIL", new(),
          {"n": {"check": {"old": refuses, "new": f.errors("U0101 6:9", "U2001 7:1")}}}, "still reports")
    check("a program of examples/ fails", "FAIL", lambda: (
        new()(), f.remove(f"{f.gate.CONFORMANCE}/types/n"), f.write("examples/new/ita.una", "ita new\n  version 0.1.0\n  edition 0.5\n"),
        f.write("examples/new/src/main.una", "-- key: n\nmodule m\n"), f.write(f.gate.CHANGES, f'schema = "{f.gate.SCHEMA}"\n'),
        f.entry("examples/new", "0.5", line="addition", kind="addition", ref="spec/29 §5 rule 7", quotes=[f.QUOTE])),
        want="not a conformance case")
    case = f"{f.gate.CONFORMANCE}/types/n"
    check("a grant in the manifest of a dependency fails", "FAIL", new(then=lambda: f.write(
        f"{case}/deps/d/ita.una", "ita d\n  version 0.1.0\n  edition 0.5\n\nrun\n  entry d\n  grants\n    clock\n")), want="item (e)")
    check("a limit line on `console` fails", "FAIL",
          new(manifest="\nrun\n  entry m\n  grants\n    console\n      limit 3\n"), want="item (e)")
    check("a line of `escapes` fails", "FAIL", new(manifest="\nescapes\n  checked 3\n"), want="item (e)")

    def toml(rest="", package=""):
        def write():
            f.git("rm", "-qf", "--ignore-unmatch", f"{case}/ita.una")
            f.remove_file(f"{case}/ita.una")
            f.write(f"{case}/una.toml", f'[package]\nname = "n"\nversion = "0.1.0"\nedition = "0.3"\n{package}{rest}')
        return new(edition="0.3", then=write)
    check("a `una.toml` that grants `console` passes", "PASS", toml('[run]\nentry = "m"\ngrants = ["console"]\n'))
    check("a `una.toml` with a profile and a memory budget passes", "PASS",
          toml('[run]\nentry = "m"\nmax_memory = 9\n', package='profile = "systems"\n'))
    for name, more in (("another grant", {"rest": '[run]\nentry = "m"\ngrants = ["console", "clock"]\n'}),
                       ("a trusted module", {"rest": '[trusted]\nmodules = ["m"]\n'}),
                       ("a ceiling", {"rest": '[boundaries]\nm = ["Console"]\n'}),
                       ("a table of labels", {"rest": '[labels]\nm = "internal"\n'}),
                       ("an unknown key of `run`", {"rest": '[run]\nentry = "m"\nother = 9\n'}),
                       ("an unknown key of `package`", {"package": 'other = "x"\n'})):
        check(f"a `una.toml` with {name} fails", "FAIL", toml(**more), want="item (e)")
    for name, line in (("edition", "- **x** (#7, a change of the edition `0.4` preview; kind: addition)\n"),
                       ("issue", "- **x** (#8, a change of the edition `0.5` preview; kind: addition)\n")):
        check(f"a changelog line of another {name} fails", "FAIL",
              new(then=lambda line=line: f.write("changelog.d/7-x.md", line)), want="no rule 6 entry")
    check("a `grant:` beyond `console` fails", "FAIL", new(grant="clock"))
    check("a grant of the manifest beyond `console` fails", "FAIL",
          new(manifest="\nrun\n  entry m\n  grants\n    clock\n"))
    check("a `may` ceiling fails", "FAIL", new(manifest="\nboundaries\n  m\n    may Console[print]\n"))
    check("a trusted module fails", "FAIL", new(manifest="\ntrusted\n  m\n"))
    check("`console` passes", "PASS", new(grant="console", manifest="\nrun\n  entry m\n  grants\n    console\n"))
    check("edition 0.3 with the sentence of spec/13 §7 passes", "PASS", new(edition="0.3"))
    check("edition 0.3 with another sentence fails", "FAIL", new({"permits": "Anything."}, edition="0.3"))
    check("a line that says another kind fails", "FAIL", new(line="looser"))
