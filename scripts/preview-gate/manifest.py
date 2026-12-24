"""The preview gate's one reader of a package's manifest.

No command of `una` prints a manifest: `una --json report` gives neither the grants nor the entry,
and this holds for the previous release too. So the gate reads `ita.una` itself, by the rules of
`una`'s lexer and grammar (`spec/01 §1` and `§2`, `spec/30 §1` and `§2`): `\\r\\n` is a line end, a
comment starts at `--` outside a text literal and ends its line, a line that is blank or only a
comment has no indentation, a line inside brackets continues the one before it, and each level is
two spaces.

It is strict: what it cannot read raises `Unread`, and no caller may take that for "the manifest
does not say so" (review of #2888, H1).

Cost: linear in the text.
"""

import collections
import tomllib

SECTIONS = ("sources", "needs", "replace", "trust", "labels", "trusted", "escapes", "boundaries",
            "contracts", "run", "drive", "serve")
GRANTS = ("console", "clock", "env", "keys", "files", "http", "serve")
LINES = {"run": ("entry", "max_memory", "grants"), "drive": ("module", "ticks", "budget"),
         "serve": ("module", "within")}
# A line of the file: its text with the comment dropped and each run of blanks outside a text
# literal made one space, and the lines below it.
Line = collections.namedtuple("Line", "text children")


class Unread(Exception):
    """A manifest that this reader cannot read."""


def words(raw, number, depth):
    """The text of a physical line without its indentation and its comment, and the depth of the
    brackets open after it."""
    out, i, blank = [], 0, False
    while i < len(raw):
        c = raw[i]
        if c in " \t":
            blank, i = True, i + 1
            continue
        if raw.startswith("--", i):
            break
        if blank and out:
            out.append(" ")
        blank = False
        start = i
        if c == '"':
            i += 1
            while i < len(raw) and raw[i] != '"':
                i += 2 if raw[i] == "\\" else 1
            if i >= len(raw):
                raise Unread(f"line {number}: a text literal does not end")
        depth += (c in "([") - (c in ")]")
        if depth < 0:
            raise Unread(f"line {number}: a bracket closes nothing")
        i += 1
        out.append(raw[start:i])
    return "".join(out), depth


def lines(data):
    """The top-level lines of an `ita.una`, each with the lines below it."""
    if isinstance(data, bytes):
        try:
            data = data.decode("utf-8")
        except UnicodeDecodeError as error:
            raise Unread(f"it is not UTF-8 ({error})") from None
    root, depth = [], 0
    levels = [(0, root)]  # the open levels: their width, and the lines read at each
    last = None
    for number, raw in enumerate(data.replace("\r\n", "\n").split("\n"), 1):
        # Every other separator that `str.splitlines` knows, a lone `\r`, a byte order mark and
        # the control characters are no line end for `una`.
        odd = next((c for c in raw if c != "\t" and not c.isprintable()), None)
        if odd is not None:
            raise Unread(f"line {number}: the character U+{ord(odd):04X}")
        body = raw.lstrip(" \t")
        if not body or body.startswith("--"):
            continue
        indent = raw[:len(raw) - len(body)]
        inside = depth > 0
        text, depth = words(body, number, depth)
        if inside:
            if not indent:
                raise Unread(f"line {number}: a line at column 1 inside brackets")
            last[0] = f"{last[0]} {text}"
            continue
        if "\t" in indent:
            raise Unread(f"line {number}: a tab in the indentation")
        if len(indent) == levels[-1][0] + 2 and levels[-1][1]:
            levels.append((len(indent), levels[-1][1][-1][1]))
        while levels[-1][0] > len(indent):
            levels.pop()
        if levels[-1][0] != len(indent):
            raise Unread(f"line {number}: an indentation of {len(indent)} spaces")
        last = [text, []]
        levels[-1][1].append(last)
    if depth:
        raise Unread("a bracket does not end")

    def frozen(line):
        return Line(line[0], [frozen(c) for c in line[1]])
    return [frozen(line) for line in root]


def sections(data):
    """The sections of an `ita.una`: {name: its lines}. A line that is not the head, or not a
    section alone on its line, once and in its order, is not read."""
    found = lines(data)
    if not found or found[0].text.split(" ")[0] != "ita":
        raise Unread("it does not start with `ita <name>`")
    out = {}
    for line in found[1:]:
        if line.text not in SECTIONS or line.text in out or \
                any(SECTIONS.index(name) > SECTIONS.index(line.text) for name in out):
            raise Unread(f"{line.text!r} is not a section, or not in its place")
        out[line.text] = line.children
    for name, known in LINES.items():
        first = [c.text.split(" ")[0] for c in out.get(name, ())]
        if len(set(first)) != len(first) or not set(first) <= set(known):
            raise Unread(f"the lines of `{name}` are {first}")
    return out


def grant_lines(run):
    """The grants of a `run` section, given its lines: the lines below `grants`."""
    found = [c for c in run if c.text.split(" ")[0] == "grants"]
    if not found or (found[0].text == "grants none" and not found[0].children):
        return []
    grants = found[0].children
    if found[0].text != "grants" or not grants or any(g.text.split(" ")[0] not in GRANTS for g in grants):
        raise Unread("the `grants` of `run`")
    return grants


def runs(ita, toml):
    """What a package's manifest, `ita.una` or `una.toml` as bytes or None, has to run: "serve"
    when it would listen on the network (a `serve` section or grant), "drive" for a `drive`
    section, "entry" for an entry, and None when it has none of these sections."""
    if ita is not None:
        found = sections(ita)
        run = found.get("run", [])
        serves = "serve" in found or any(g.text.split(" ")[0] == "serve" for g in grant_lines(run))
        entry = any(c.text.split(" ")[0] == "entry" for c in run)
        drives, declared = "drive" in found, "run" in found
    elif toml is not None:
        try:
            doc = tomllib.loads(toml.decode("utf-8"))
        except (UnicodeDecodeError, tomllib.TOMLDecodeError) as error:
            raise Unread(f"una.toml: {error}") from None
        run = doc.get("run", {})
        grants = run.get("grants", []) if isinstance(run, dict) else None
        if not isinstance(grants, list) or not all(isinstance(g, str) for g in grants):
            raise Unread("the `run` table of una.toml")
        serves = any(g.split(":")[0] == "serve" for g in grants)
        entry, drives, declared = "entry" in run, False, "run" in doc
    else:
        raise Unread("the package has no manifest")
    if serves:
        return "serve"
    if entry and drives:
        raise Unread("it has both an entry and a `drive` section")
    if declared and not entry and not drives:
        raise Unread("its `run` section names nothing to run")
    return "entry" if entry else "drive" if drives else None


def self_test(results):
    """The tests of this module: (name, ok, detail) in `results`."""
    head = "ita x\n  version 0.1.0\n  edition 0.5\n\n"
    run = head + "run\n  entry m\n  grants\n    console\n"
    server = head + "run\n  grants\n    serve \"http://127.0.0.1:1\"\n\nserve\n  module m\n"
    driven = head + "run\n  grants\n    console\n\ndrive\n  module m\n  ticks 5\n"

    def said(text, toml=None):
        try:
            return runs(None if text is None else text.encode("utf-8", "surrogateescape"), toml)
        except Unread:
            return "unread"
    for name, want, text in (
            ("an entry", "entry", run), ("a server", "serve", server), ("a driver", "drive", driven),
            ("no section to run", None, head),
            ("a comment on the `run` line of a server", "serve", server.replace("run\n", "run  -- the server\n")),
            ("a comment with no space before it", "serve", server.replace("run\n", "run--the server\n")),
            ("a comment on the `run` line of an entry", "entry", run.replace("run\n", "run -- it\n")),
            ("a comment on the `drive` line", "drive", driven.replace("drive\n", "drive  -- it\n")),
            ("a comment line at column 1 below `run`", "serve", server.replace("run\n", "run\n-- a note\n")),
            ("a comment line at an odd column", "serve", server.replace("run\n", "run\n     -- a note\n")),
            ("a comment on the `grants` line", "serve", server.replace("grants\n", "grants -- a note\n")),
            ("a grant with more blanks", "serve", server.replace("    serve \"", "    serve \t \"")),
            ("a blank after `run`", "serve", server.replace("run\n", "run \t\n")),
            ("`\\r\\n` line ends", "serve", server.replace("\n", "\r\n")),
            ("a `serve` section with no grant", "serve", head + "serve\n  module m\n"),
            ("`--` in a text literal", "serve", server.replace("127.0.0.1", "a--b")),
            ("a line inside brackets", "entry", head + "needs\n  a\n    may C[x,\n  y]\n\n" + run[len(head):]),
            ("`grants none`", "entry", run.replace("grants\n    console\n", "grants none\n")),
            ("a separator of `splitlines` that is none for `una`", "unread", head + "-- a\u2028run\n"),
            ("a lone `\\r`", "unread", run.replace("run\n", "run\r")),
            ("a byte order mark", "unread", "\ufeff" + run), ("text that is not UTF-8", "unread", head + "-- \udcff\n"),
            ("a tab in the indentation", "unread", run.replace("  entry", "\tentry")),
            ("an odd indentation", "unread", run.replace("  entry", "   entry")),
            ("an unknown section", "unread", head + "runs\n  entry m\n"),
            ("a word after a section", "unread", run.replace("run\n", "run x\n")),
            ("a section twice", "unread", run + "\nrun\n  entry m\n"),
            ("an unknown line of `run`", "unread", run.replace("entry", "start")),
            ("an unknown grant", "unread", run.replace("console", "listen")),
            ("a `run` section that names nothing to run", "unread", run.replace("  entry m\n", "")),
            ("an entry and a driver", "unread", run + "\ndrive\n  module m\n  ticks 5\n"),
            ("a text literal that does not end", "unread", server.replace(":1\"", ":1")),
            ("an empty file", "unread", "")):
        got = said(text)
        results.append((f"manifest: {name}: {want}", got == want, [str(got)]))
    for name, want, toml in (
            ("an entry of una.toml, with a comment", "entry", b'[run]  # it\nentry = "m"\n'),
            ("una.toml with no `run` table", None, b'[package]\nname = "x"\n'),
            ("a `run` table that names nothing", "unread", b'[run]\ngrants = ["console"]\n'),
            ("a una.toml that does not parse", "unread", b"[run\n"), ("no manifest", "unread", None)):
        got = said(None, toml)
        results.append((f"manifest: {name}: {want}", got == want, [str(got)]))
