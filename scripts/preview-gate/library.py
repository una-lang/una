"""The justification `added-library-function` of the preview gate (ADR 0121, amendment of 2026-12-29, item 1).

The Core export of a program lists the signature of every library function of its edition, called
or not, so a function that a release adds makes every export of the edition differ. One entry of
tests/conformance/preview-changes.toml covers an edition, with `case` "*" and one more field:

  functions  the functions that the candidate adds to `library`, each "module.name"

The gate decides the edition that defines each function from the candidate alone (`defined`): the rule of
`ref` names the function or the method that it implements; a construct of that section in the ledger, of an
accepted record, names it too; no construct of a later edition than the entry's names it or is of that section;
and no later edition stands in the rule, or in a sentence of the section that names the function. Review judges
what remains: a function of a later edition that neither the ledger nor the section marks as later.

The entry covers a program only when the functions that the candidate's `library` has and the previous
release's has not are exactly those, no other part of the candidate's export names one of them, and
the two exports are equal byte for byte once those signatures alone are out of the candidate's
(`take_out`). Every other output is compared as before. A function that is gone, renamed or changed
is therefore a difference as before, and so is a program that uses a new one. A program that the
entry covers counts as a difference. The signature of each function and the function before it in
the list are the same in every program, and are printed once for review, since the previous release
has nothing to compare them with.

Cost: one pass over each Core export, with a hash set of the names.
"""

import json
import re

import addition

KIND = "added-library-function"
FIELDS = {"functions": list}
SCHEMA = "una.core/1"
# A construct of the ledger (crates/una-project/src/ledger.rs): its edition, its record and its section.
CONSTRUCT = re.compile(r'^    Entry \{$(.*?)^    \},$', re.MULTILINE | re.DOTALL)
FIELD = {"edition": re.compile(r"^        edition: Edition::V([0-9]+)_([0-9]+),$", re.MULTILINE),
         "record": re.compile(r'^        record: "ADR ([0-9]{4})",$', re.MULTILINE),
         "spec": re.compile(r'^        spec: "(spec/[0-9]{2} §[0-9]+)",$', re.MULTILINE)}
EDITIONS_IN_LEDGER = re.compile(r"\bedition: Edition::V")
LISTS = re.compile(r"^        (?:prelude|methods): &\[(.*?)\],$", re.MULTILINE | re.DOTALL)
PROGRAM = re.compile(r'\bprogram:\s*"((?:[^"\\]|\\.)*)"', re.DOTALL)


def name_of(signature):
    """A signature's function as "module.name", or None for a signature that does not read."""
    path = signature.get("path") if isinstance(signature, dict) else None
    if not isinstance(path, dict) or not isinstance(path.get("module"), str) or not isinstance(path.get("name"), str):
        return None
    return f"{path['module']}.{path['name']}"


def signatures(result):
    """The library of a normalized `una core` result by its functions' names, or None."""
    doc = result.get("output") if isinstance(result, dict) else None
    if not isinstance(doc, dict) or doc.get("schema") != SCHEMA or not isinstance(doc.get("library"), list):
        return None
    names = [name_of(s) for s in doc["library"]]
    return None if None in names or len(set(names)) != len(names) else dict(zip(names, doc["library"]))


def strings(value):
    """Every string of a JSON value, its keys included. The gate takes one that is a function's name, or
    its "module.name", for a mention of it, wherever it is: Core writes a reference as an object whose `name`
    is that string, and a text literal that is equal to it counts too. The export has no comments."""
    todo = [value]
    while todo:
        value = todo.pop()
        if isinstance(value, str):
            yield value
        elif isinstance(value, dict):
            todo += [*value, *value.values()]
        elif isinstance(value, list):
            todo += value


def take_out(before, after, functions):
    """(the candidate's `una core` result without the signatures of `functions`, what was taken out:
    (name, the function before it, its signature) of each), or (`after`, ()) when the entry does not
    cover the program."""
    if not functions:
        return after, ()
    old, new = signatures(before), signatures(after)
    if old is None or new is None or set(new) - set(old) != set(functions):
        return after, ()
    doc = dict(after["output"], library=[s for name, s in new.items() if name in old])
    called = {name.rpartition(".")[2] for name in functions}
    if any(text in called or text in functions for text in strings(doc)):
        return after, ()
    order = [None, *new]
    return dict(after, output=doc), tuple(sorted((name, order[order.index(name) - 1] or "the start", json.dumps(new[name]))
                                                 for name in functions))


def judge(e, edition, taken):
    """(why the entry does not hold, or None; the lines to log). `taken` counts the programs of the
    edition by (whether they differ in that alone, what was taken out of their exports)."""
    forms = {form for _, form in taken}
    if not forms:
        return "it covers no program of the edition", []
    if len(forms) > 1:
        return f"its functions have {len(forms)} forms or places in the programs of the edition, and one is allowed", []
    found, = forms
    return None, [f"added library function: edition {edition}: `{name}` after `{before}`, for review: {signature}"
                  for name, before, signature in found] + [
        f"added library function: edition {edition}: {taken[(True, found)]} programs differ in the {len(found)} added functions "
        f"alone, and {taken[(False, found)]} more also differ elsewhere, which needs an entry of its own"]


def summary(log):
    """What the PASS line says of the entries that hold."""
    editions = [line.split("(edition ")[1].split(")")[0] for line in log if line.startswith(f"  justified: {KIND} (edition ")]
    return f"; added library functions in the Core export of editions {', '.join(editions)}" if editions else ""


def constructs(text):
    """The ledger's constructs as (edition, record, section, the names that it gives: those of its `prelude` and
    `methods`, and the words in backquotes of the programs of its clashes), or None when one does not read."""
    found = []
    for block in CONSTRUCT.findall(text):
        fields = [pattern.search(block) for pattern in FIELD.values()]
        if None in fields:
            return None
        names = {name for part in LISTS.findall(block) for name in re.findall(r'"(\w+)"', part)}
        names |= {name for program in PROGRAM.findall(block) for name in re.findall(r"`(\w+)`", program)}
        edition, record, spec = fields
        found.append(((int(edition[1]), int(edition[2])), record[1], spec[1], names))
    return found if found and len(found) == len(EDITIONS_IN_LEDGER.findall(text)) else None


def names_later(text, later):
    """The first of the editions `later` whose number the text has, or None."""
    return next((edition for edition in later if re.search(rf"(?<![\w.]){re.escape(edition)}(?!\.?\d|\w)", text)), None)


def defined(gate, cand, e, edition):
    """Why the candidate does not define the entry's functions in this edition or an earlier one, or None."""
    ref, own = e["ref"], tuple(map(int, edition.split(".")))
    section = ref.partition(" rule ")[0]
    ledger = constructs(cand.text(gate.LEDGER))
    if ledger is None:
        return "a construct of the ledger does not read"
    late = [when for when, _, spec, _ in ledger if spec == section and when > own]
    if late:
        return (f"{section} is of edition {max(late)[0]}.{max(late)[1]} in the ledger, later than {edition}: "
                "its functions are not of this edition")
    text, whole = (addition.rule_text(gate, cand, place)[1] for place in (ref, section))
    known = {tuple(map(int, v)) for v in re.findall(r"\bV([0-9]+)_([0-9]+)\b", cand.text(gate.MANIFEST))}
    later = [f"{major}.{minor}" for major, minor in sorted(known) if (major, minor) > own]
    found = names_later(text, later)
    if found:
        return f"{ref} of the candidate names edition {found}, later than {edition}"
    methods = re.findall(r"`[a-z]\w*\.([a-z]\w*)\(", text)
    sentences = [s for line in whole.splitlines() for s in re.split(r"(?<=\.)\s+", line)]
    for name in (path.rpartition(".")[2] for path in e["functions"]):
        words = {method for method in methods if name.endswith("_" + method)} | {name}
        if words == {name} and f"`{name}`" not in text:
            return f"{ref} of the candidate names neither `{name}` nor a method that it implements"
        naming = [(when, record, spec) for when, record, spec, names in ledger if names & words]
        late = [when for when, _, _ in naming if when > own]
        if late:
            return f"the ledger names `{name}` or its method in edition {max(late)[0]}.{max(late)[1]}, later than {edition}"
        records = [record for _, record, spec in naming if spec == section]
        if not records:
            return f"no construct of {section} in the ledger names `{name}` or its method"
        problem = next(filter(None, (addition.unaccepted(cand, record) for record in records)), None)
        if problem:
            return problem
        word = re.compile(rf"(?<!\w)(?:{'|'.join(map(re.escape, sorted(words)))})(?!\w)")
        found = next(filter(None, (names_later(s, later) for s in sentences if word.search(s))), None)
        if found:
            return f"a sentence of {section} names `{name}` or its method with edition {found}, later than {edition}"
    return None


def problem_of(gate, cand, e, edition):
    """Why the entry's own fields do not hold, or None."""
    names = e["functions"]
    if not names or len(set(names)) != len(names) or not all("." in n and all(n.split(".")) for n in names):
        return "`functions` is not a list of different functions, each \"module.name\""
    return defined(gate, cand, e, edition)


def self_test(fixture):
    """The conformance of the amendment for this kind, on the repository of fixture.py."""
    f = fixture

    def sig(name, result="Int"):
        return {"path": {"module": "prelude", "name": name}, "params": [], "result": result}

    def core(*library, modules=(), **more):
        return {"schema": SCHEMA, "modules": list(modules), "library": [sig(x) if isinstance(x, str) else x for x in library], "host": [], **more}
    old, new = core("a", "c"), core("a", "b", "c")
    line = "added library function, `spec/29 §5 rule 1`"
    named = f.NUMERICS_AFTER.replace("1. **Order.** A rule.", "1. **Order.** `b`, `x.d()` and `c`.")

    def ledger(edition="0_5", record="0114", section="spec/29 §5", names=("b", "c"), more=(), rule=named):
        """The candidate's rule that names the functions, and the ledger's constructs: one that names them, by its
        `prelude` or in a clash, and `more`, each (edition, section, names)."""
        f.write(f.NUMERICS, rule)
        f.write(f.gate.LEDGER, "pub static LEDGER: [Entry; 1] = [\n" + "".join(
            f"    Entry {{\n        name: \"order\",\n        edition: Edition::V{e},\n        record: \"ADR {record}\",\n"
            f"        spec: \"{s}\",\n        prelude: &[{', '.join(map(json.dumps, ns))}],\n        clashes: &[Clash {{\n"
            f"            program: \"a function `{'d' if ns else 'other'}` \\\n                      of one\",\n        }}],\n    }},\n"
            for e, s, ns in ((edition, section, names), *more)) + "];\n")

    def ledger_text():
        with open(f"{f.repo}/{f.gate.LEDGER}", encoding="utf-8") as file:
            return file.read()

    def grown(edition="0.5", functions=("prelude.b",), ref="spec/29 §5 rule 1", line=line, path="*", then=None, **more):
        def edits():
            ledger()
            f.case("types/n", edition=edition)
            f.case("types/o", edition=edition)
            f.entry(path, edition, line=line, kind=KIND, ref=ref, functions=list(functions), **more)
            if then:
                then()
        return edits

    def both(after, before=old, **more):
        return {"n": {"core": {"old": before, "new": after}, **more}}

    def check(name, verdict, documents, edits=None, want=None, served=None):
        if served:
            documents = dict(documents, **{"--version": f"editions: 0.3, 0.4, 0.5, {served}"})
        f.scenario("added library function: " + name, verdict, documents, edits or grown(), want)
    check("a function that the entry names passes, and its signature is printed", "PASS", both(new),
          want="`prelude.b` after `prelude.a`, for review: {\"path\"")
    check("the program counts as a difference", "PASS", both(new), want="0.5: 1 of ")
    check("with no entry it fails", "FAIL", both(new), lambda: f.case("types/n"), "no justification")
    only = "differs at /output"
    for name, after in (
            ("a changed contract of an old function", core("a", "b", sig("c", "Text"))),
            ("an old function that is gone", core("a", "b")),
            ("two old functions that change places", core("c", "b", "a")),
            ("a function that the entry does not name", core("a", "b", "c", "d")),
            ("a function twice", core("a", "b", "b", "c")),
            ("another declaration of the program", core("a", "b", "c", modules=[{"path": "m", "decls": ["x"]}])),
            ("a program that names the function", core("a", "b", "c", modules=[{"call": {"module": "prelude", "name": "b"}}])),
            ("a library signature that names the function", core("a", "b", "c", {"path": {"module": "prelude", "name": "e"}, "calls": "b"})),
            ("a host declaration that names the function", dict(new, host=[{"name": "b"}])),
            ("a key after the library", dict(new, file_state={"level": "secret"})),
            ("another edition of the document", dict(new, schema="una.core/2")),
            ("another exit code", {"exit": 1, "doc": new})):
        check(f"{name} fails", "FAIL", both(after), want="differs at /exit" if "exit" in after else only)
    check("a change behind the function fails, although the program names no function", "FAIL", both(
        core("a", "b", "c", modules=["y"]), core("a", "c", modules=["x"])), want="differs at /output/modules/0")
    check("a function that the entry names and no program has fails", "FAIL", both(new), grown(functions=("prelude.b", "prelude.y_d")), only)
    check("another output that differs needs an entry of its own", "FAIL", both(
        new, report={"old": {"schema": "una.report/3"}, "new": {"schema": "una.report/3", "proven": 1}}), want="`una report` differs")
    twice = {"n": {"core": {"old": old, "new": new}}, "o": {"core": {"old": old, "new": core("a", sig("b", "Text"), "c")}}}
    check("another signature in one program fails", "FAIL", twice, want="2 forms or places")
    moved = {"n": {"core": {"old": old, "new": new}}, "o": {"core": {"old": old, "new": core("a", "c", "b")}}}
    check("another place in one program fails", "FAIL", moved, want="2 forms or places")
    check("a program of another edition is not covered", "FAIL", both(new), grown("0.6", then=lambda: f.case("types/n")), only, served="0.6")
    # The leak: a function of edition 0.5 in the library of edition 0.4, with an entry that is well formed.
    check("a function of edition 0.5 that leaks into edition 0.4 fails", "FAIL", both(new), grown("0.4"),
          "is of edition 0.5 in the ledger, later than 0.4")
    # The leak of a function of edition 0.6 into 0.5, by each place that may say so.
    marked, other = named.replace("`c`.", "`c`. Edition `0.6` adds `b`."), named.replace("A range.", "A range. Edition `0.6` adds `b` here.")
    for name, args, why in (
            ("whose section's constructs, all of 0.5, do not name it", {"names": ("z",)}, "no construct of spec/29 §5 in the ledger names `b`"),
            ("whose section also has a construct of 0.6", {"more": (("0_6", "spec/29 §5", ()),)}, "is of edition 0.6 in the ledger, later than 0.5"),
            ("that a construct of 0.6 names in another section", {"more": (("0_6", "spec/29 §6", ("b",)),)}, "names `b` or its method in edition 0.6"),
            ("whose rule names 0.6", {"rule": marked}, "rule 1 of the candidate names edition 0.6"),
            ("that another sentence of the section names with 0.6", {"rule": other}, "a sentence of spec/29 §5 names `b`")):
        assert "rule" not in args or args["rule"] != named
        check(f"a function of edition 0.6 in 0.5 fails: one {name}", "FAIL", both(new), grown(then=lambda args=args: ledger(**args)), why)
    check("a construct that the gate cannot find in the ledger fails", "FAIL", both(new), grown(then=lambda: (ledger(), f.write(
        f.gate.LEDGER, ledger_text() + "const ONE: Entry = Entry { edition: Edition::V0_6 };\n"))), "does not read")
    check("a sentence of the section on 0.6 that does not name the function passes", "PASS", both(new), grown(then=lambda: ledger(
        rule=named.replace("A range.", "A range. Edition `0.6` adds `q`."))), "`prelude.b` after")
    check("a construct of 0.6 that names other functions in another section passes", "PASS", both(new), grown(then=lambda: ledger(
        more=(("0_6", "spec/29 §6", ()),))), "`prelude.b` after")
    check("a function of edition 0.5 in edition 0.6 passes", "PASS", both(new), grown("0.6"), "edition 0.6: `prelude.b`", served="0.6")
    for name, args, why in (("a section with no construct in the ledger", {"section": "spec/29 §6"}, "no construct of spec/29 §5 in the ledger names"),
                            ("a construct whose edition does not read", {"edition": "X"}, "does not read"),
                            ("a construct of no accepted record", {"record": "0115"}, "ADR 0115 has no single file")):
        check(f"{name} fails", "FAIL", both(new), grown(then=lambda args=args: ledger(**args)), why)
    check("a rule that does not name the function fails", "FAIL", {"n": {"core": {"old": old, "new": core("a", "c", "z")}}},
          grown(functions=("prelude.z",)), "names neither `z`")
    method = {"n": {"core": {"old": old, "new": core("a", "c", "x_d")}}}
    check("a rule that names the function's method passes", "PASS", method, grown(functions=("prelude.x_d",)), "`prelude.x_d` after")
    # A mention that both releases have, so nothing else tells the exports apart.
    for name, value, verdict in (("a reference", {"module": "prelude", "name": "b"}, "FAIL"), ("a qualified name", "prelude.b", "FAIL"),
                                 ("a declaration of that name", {"name": "b"}, "FAIL"), ("a text literal equal to the name", {"kind": "text", "value": "b"}, "FAIL"),
                                 ("a key of that name", {"b": 1}, "FAIL"), ("a longer text with the name in it", {"kind": "text", "value": "a b"}, "PASS")):
        check(f"{name}, in both exports, {'is a mention' if verdict == 'FAIL' else 'is no mention'}", verdict, both(
            core("a", "b", "c", modules=[value]), core("a", "c", modules=[value])), want=only if verdict == "FAIL" else "`prelude.b` after")
    check("an entry that covers no program fails", "FAIL", {}, want="covers no program")
    check("two entries of one edition fail", "FAIL", both(new), grown(then=lambda: f.entry(
        "*", "0.5", line=line, kind=KIND, ref="spec/29 §5 rule 1", functions=["prelude.c"])), "two entries")
    check("a rule that the candidate lacks fails", "FAIL", both(new), grown(ref="spec/29 §5 rule 99", line=line.replace("rule 1", "rule 99")), "has no rule 99")
    check("a line that names another rule fails", "FAIL", both(new), grown(line=line.replace("rule 1", "rule 2")), "no rule 6 entry")
    check("a line that says another kind fails", "FAIL", both(new), grown(line="looser, `spec/29 §5 rule 1`"), "no rule 6 entry")
    check("edition 0.3 has none", "FAIL", both(new), grown("0.3"), "edition 0.3 allows only")
    check("a stable edition has none", "FAIL", both(new), grown("0.6", then=lambda: f.stable("0.6")), "is not a preview", served="0.6")
    check("an empty list of functions fails", "FAIL", both(new), grown(functions=()), "not a list of different functions")
    check("an entry for one case stops the gate", "UNREADABLE", both(new), grown(path="types/n"), "is not {case")
