"""The justification `addition` of the preview gate (ADR 0121, amendment of 2026-12-23, item 1).

A construct that the previous release does not implement makes a new conformance case behave
differently: `una` of that release refuses the program, and the candidate accepts it or refuses it
with other errors. An entry of tests/conformance/preview-changes.toml of this kind has two more
fields:

  quotes   the sentences of the specification at the previous release's tag that say of the
           construct that it is not implemented yet; each occurs there once, in the file of
           `ref`, and the candidate's file no longer has it. Without the field, that file at the
           tag must have no rule `ref`
  permits  edition 0.3 alone: the sentence of `spec/13 §7` at the tag that lets a later release
           accept the construct in that edition

The gate checks items (a), (b), (d), (e), (g), (h) and, of (c), that `ref` is a rule of the
candidate that names an accepted record, and the quotes. It prints each error that the previous
binary reports and the candidate's does not. Review judges that the rule defines the form the case
uses, that no other rule of the tag defines it, that `permits` covers it, and (f): the form aside,
the program keeps every refusal of the rules before the feature.

Cost: the specification file of `ref` and `spec/13`, at two revisions, per entry.
"""

import collections
import re
import tomllib

FIELDS = {"quotes": list, "permits": str}
RECORD = re.compile(r"\bADR ([0-9]{4})\b")
# What a case may hold (item (e)): `console`, or no grant at all.
GRANTS = {"console", "run: grants none"}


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


def specification(gate, base, cand, base_rev, e, edition):
    """Items (c) and (g): why the entry's rule, quotes or permission do not hold, or None."""
    ref = e["ref"]
    problem = gate.spec_rule(cand, ref)
    if problem:
        return problem
    path, text = rule_text(gate, cand, ref)
    named = [r for r in RECORD.findall(text)
             if any(p.startswith(f"docs/adr/{r}-") for p in cand.blobs)]
    if not named:
        return f"{ref} of the candidate names no record of docs/adr"
    before, after = base.text(path, required=False) or "", cand.text(path)
    quotes = e.get("quotes", ())
    if not quotes and gate.spec_rule(base, ref) is None:
        return (f"{base_rev} has {ref} already, and the entry quotes no sentence there that says the "
                "construct is not implemented yet")
    for quote in quotes:
        if not quote.strip() or before.count(quote) != 1:
            return f"the quoted sentence is not once in {path} at {base_rev}: {quote!r}"
        if quote in after:
            return f"the candidate's {path} still has the quoted sentence: {quote!r}"
    if edition == "0.3":
        text = base.text(gate.SPEC)
        head = re.search(r"^## 7\.", text, re.MULTILINE)
        end = re.compile(r"^## ", re.MULTILINE).search(text, head.end()) if head else None
        section = text[head.end():end.start() if end else len(text)] if head else ""
        if not e.get("permits", "").strip() or e["permits"] not in section:
            return f"edition 0.3: `permits` is not a sentence of spec/13 §7 at {base_rev} (item (g))"
    elif "permits" in e:
        return "`permits` is a field of edition 0.3 alone"
    return None


def authority(gate, tree, case):
    """Item (e): what the case holds beyond `console`, or an empty set. Every manifest of the
    case counts, a dependency's too; a `una.toml` with a table or a key not known here counts."""
    found = {m.group(1) for line in case.expect[0] for m in [gate.GRANT_LINE.fullmatch(line)] if m}
    for name, _ in case.files:
        if name.split("/")[-1] == "ita.una":
            found |= gate.manifest_grants(tree.text(gate.file_path(case, name)), None)
        elif name.split("/")[-1] == "una.toml":
            doc = tomllib.loads(tree.text(gate.file_path(case, name)))
            run = doc.get("run", {})
            found |= set(run.get("grants", ()))
            found |= {f"una.toml: {k}" for k in set(doc) - {"package", "run"}}
            found |= {f"una.toml: run.{k}" for k in set(run) - {"entry", "grants"}}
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
    held = authority(gate, ctx.cand, ctx.new[ctx.path])
    if held:
        return f"the case holds {', '.join(sorted(held))}: an addition holds no grant but `console` (item (e))", []
    problem = specification(gate, ctx.base, ctx.cand, ctx.base_rev, ctx.entry, ctx.edition)
    if problem:
        return problem, []
    gone = collections.Counter(detail["places"]["base"]) - collections.Counter(detail["places"]["candidate"])
    notes = [f"addition: only the previous binary reports {code} at {where}, for review (item (f))"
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

    def check(name, verdict, edits, documents=was, want=None):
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
    check("a rule that names no record fails", "FAIL", new({"ref": "spec/29 §5 rule 1"}))
    check("a `grant:` beyond `console` fails", "FAIL", new(grant="clock"))
    check("a grant of the manifest beyond `console` fails", "FAIL",
          new(manifest="\nrun\n  entry m\n  grants\n    clock\n"))
    check("a `may` ceiling fails", "FAIL", new(manifest="\nboundaries\n  m\n    may Console[print]\n"))
    check("a trusted module fails", "FAIL", new(manifest="\ntrusted\n  m\n"))
    check("`console` passes", "PASS", new(grant="console", manifest="\nrun\n  entry m\n  grants\n    console\n"))
    check("edition 0.3 with the sentence of spec/13 §7 passes", "PASS", new(edition="0.3"))
    check("edition 0.3 with another sentence fails", "FAIL", new({"permits": "Anything."}, edition="0.3"))
    check("a line that says another kind fails", "FAIL", new(line="looser"))
