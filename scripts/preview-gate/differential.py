"""The second stage of the preview gate: the cross-release differential of ADR 0144 G6.

Two binaries, the previous release's `una` and the candidate's, run on one corpus, and their
outputs are compared byte for byte after the volatile fields of `volatile.txt` (beside this file)
are removed (ADR 0144 G6 items 1 to 3, change C1; ADR 0121, amendment of 2026-12-10, item 3).

The corpus (G6 item 2), read from git at the previous release's tag and at the candidate:
  - the conformance cases of these editions at both revisions (`tests/conformance`);
  - the packages of `examples/`;
  - the packages of `docs/std/examples/`;
  - the hunt's regression corpus (`scripts/security-hunt/fixtures/corpus`);
  - the hunt's fixed slice, which the generators at each revision make (`hunt_slice.py`).
A program is identified by its files: a path whose files are byte-identical at both revisions is
one program; otherwise its version at each revision is a program of its own. Each program runs
under both binaries, so a new program passes only when both give the same output on it (G6,
"What holds").

What is compared, per program and binary (G6 item 3): `una --json check` (each diagnostic's
code and primary position, never its message), `una --json obligations` (each obligation's
identity and status), `una --json report` and `una --json core` (whole, minus the volatile
fields), and, where the program calls for them, `una --json run` (status, output, failure,
trace) and `una --json test`. The exit code of each command is compared too. A package of
`examples/` whose manifest names a `run` entry runs with `una --json run --virtual-time` under the
grants it declares, and one with a `drive` section runs so too, for DRIVEN_ITERATIONS iterations of
its driver; a package of the hunt's regression corpus runs the same way. The three servers of
`servers.py` run from scripts, in test builds. Any other package that grants `serve` or has a
`serve` section is not run (it would listen on the network), and neither is one
whose manifest the gate cannot read (`manifest.py`): a run that G6 asks for is missing, so the
program is INCOMPLETE (#3389), unless both binaries reject it, when there is no run to make. Its
other commands are compared. The log names every package that is not run. A program of the hunt's
slice runs when its manifest names an entry, under the grants it declares, and `una --json ita lock
--check`, with the program's mirrors, when the hunt judges it by that command (`hunt_slice.py`).

Every output must be the `una` JSON document of its command (`EXPECTED`), or, with exit code 1 or
2, a `una.diagnostics/1` document that rejects the program. An empty or non-JSON output, a
document of another kind, exit code 3 (an internal error, but for a case that expects it:
`internal_error.py`), or an exit code that `una` never gives
(a signal included) makes the program INCOMPLETE, never compared: two binaries that both fail the
same way would otherwise read as "no change" (ADR 0144 G6; a gate that cannot be confirmed is not
a PASS).

Solver time (G6 item 5): a program for which a binary reports an `unknown` with reason
`wallclock`, or whose command runs out of the gate's own time limit, is run once more with that
binary; if it persists, the program is INCOMPLETE, never compared and never "no change".

Cost: O(p) for p programs, times two binaries: each program is written to disk twice, each
command runs once per binary (twice for an INCOMPLETE retry), and the comparison is linear in
the size of the outputs. Programs run in parallel, `jobs` at a time.
"""

import collections
import concurrent.futures
import functools
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time

import internal_error
import library
import manifest
import previous_error
import servers

HERE = os.path.dirname(os.path.abspath(__file__))
VOLATILE = os.path.join(HERE, "volatile.txt")
COMMANDS = ("check", "obligations", "report", "core", "run", "test", "lock-check")
TIMEOUTS = {"lock-check": 300, "check": 300, "obligations": 300, "report": 300, "core": 120, "run": 120, "test": 300}
PACKAGE_SOURCES = (
    # (source, prefix, depth): a package is a directory `depth` levels below `prefix` that holds
    # `ita.una` or `una.toml`.
    ("examples", "examples", 1),
    ("std", "docs/std/examples", 2),
    ("hunt-corpus", "scripts/security-hunt/fixtures/corpus", 1),
)
CASE_TOKEN = "$CASE"
HOME_TOKEN = "$ITAOCA"
# How many iterations of its driver a package with a `drive` section runs: `examples/metronome`
# ends its first bar and starts the second.
DRIVEN_ITERATIONS = 5
# The `una` JSON document of each command (`spec/13 §5`), by its schema's name before the `/`.
EXPECTED = {"check": "una.diagnostics", "obligations": "una.obligations", "report": "una.report",
            "core": "una.core", "run": "una.run", "test": "una.test", "lock-check": "una.ita"}
REJECTION = "una.diagnostics"
# The lists that the comparison reads item by item, and what each item must have: a document
# without them would compare as "nothing found" on both sides.
ITEMS = {"una.diagnostics": ("diagnostics", ("code", "severity")), "una.ita": ("diagnostics", ("code", "severity")),
         "una.obligations": ("obligations", ("id", "status"))}
# The exit codes of `una` (crates/una-cli ExitStatus): 0 success, 1 errors in the program or failed
# tests, 2 a usage or configuration error. 3 is an internal error, never a comparable result.
DOCUMENTED_EXITS = (0, 1, 2)
# The refusals that `una` documents with no document on stdout: the command, the exit code and the
# one line on stderr. Each is compared between the binaries as it is; nothing else without a
# document passes. `una core` of a program with dependencies (spec/30, "The Core export": refused
# as a usage error, no schema defined).
DOCUMENTED_REFUSALS = {
    ("core", 2): "error: the package has dependencies, whose Core export (`una.core/2`) this release "
                 "does not write yet",
}


class VolatileError(Exception):
    """A volatile list the gate cannot read: never a PASS."""


def read_volatile(path=VOLATILE):
    """The committed volatile list: `<command> <pointer>` lines, where the pointer is a JSON
    pointer whose segments may be `*` (any key or index). Comments start with `#`. Returns the
    rules and the SHA-256 of the file, which the gate prints for the release record."""
    with open(path, "rb") as f:
        data = f.read()
    rules = []
    for number, raw in enumerate(data.decode("utf-8").splitlines(), 1):
        line = raw.split("#", 1)[0].strip()
        if not line:
            continue
        parts = line.split()
        if len(parts) != 2 or parts[0] not in COMMANDS or not parts[1].startswith("/"):
            raise VolatileError(f"{path}:{number}: not `<command> /<pointer>`: {raw!r}")
        rules.append((parts[0], tuple(parts[1].split("/")[1:])))
    return rules, hashlib.sha256(data).hexdigest()


def remove_field(doc, segments):
    """Removes every field that `segments` (with `*` wildcards) names, in place."""
    if not segments:
        return
    head, rest = segments[0], segments[1:]
    if isinstance(doc, dict):
        keys = list(doc) if head == "*" else ([head] if head in doc else [])
        for key in keys:
            if rest:
                remove_field(doc[key], rest)
            else:
                del doc[key]
    elif isinstance(doc, list):
        if head == "*":
            indexes = range(len(doc))
        elif head.isdigit() and int(head) < len(doc):
            indexes = [int(head)]
        else:
            indexes = []
        for index in reversed(list(indexes)):
            if rest:
                remove_field(doc[index], rest)
            else:
                del doc[index]


def positions(diagnostics):
    """Each diagnostic as its code and primary position: never its message (rule 16)."""
    out = []
    for d in diagnostics if isinstance(diagnostics, list) else []:
        if isinstance(d, dict):
            out.append({"code": d.get("code"), "primary": d.get("primary")})
    return out


def project(command, doc):
    """What G6 item 3 compares of a command's JSON document."""
    if not isinstance(doc, dict):
        return doc
    if command == "check":
        return {"schema": doc.get("schema"), "diagnostics": positions(doc.get("diagnostics"))}
    if command == "obligations":
        obligations = []
        for o in doc.get("obligations") or []:
            if isinstance(o, dict):
                obligations.append({k: o.get(k) for k in ("id", "kind", "source", "status", "reason")
                                    if k in o})
        return {"schema": doc.get("schema"), "obligations": obligations}
    doc = dict(doc)
    if "diagnostics" in doc:
        doc["diagnostics"] = positions(doc["diagnostics"])
    if command == "lock-check":
        doc["error"] = doc.get("error") is not None  # a message, never compared (rule 16)
    return doc


# `floors` is None, or the root-version floors ((pin, version), ...) of a program that runs with an
# Itaoca of its own, which holds only them (`hunt_slice.py`), and `mirrors` the registries
# ((source, its directory in the program), ...) that this Itaoca lists for `lock-check`. `unrun` is
# None, or why the gate does not make the `una run` that G6 asks for. `internal` is the place of the
# U8001 that a conformance case expects (`internal_error.py`), or None, and `previous` what an entry
# asks for a case on which the previous release alone ends with one (`previous_error.py`), or None.
Program = collections.namedtuple("Program", "source path edition revision files commands grants options floors "
                                 "mirrors unrun internal previous", defaults=((), None, (), None, None, None))


def wallclock(doc, command=None):
    """Whether a document holds the solver's `wallclock` reason, as a key or a string value; a
    run's `output` (the program's own text) is not read."""
    if isinstance(doc, dict):
        return any(key == "wallclock" or (not (command == "run" and key == "output") and wallclock(value))
                   for key, value in doc.items())
    if isinstance(doc, list):
        return any(wallclock(item) for item in doc)
    return doc == "wallclock"


def document(command, code, text, errors=""):
    """The `una` JSON document of a command's output, and None; or None and why the output is
    not one (H1 of the review of #3385: fail closed). A documented refusal (`DOCUMENTED_REFUSALS`)
    reads as {"refused": its line}."""
    refusal = DOCUMENTED_REFUSALS.get((command, code))
    if refusal is not None and not text.strip() and errors.strip() == refusal:
        return {"refused": refusal}, None
    if code not in DOCUMENTED_EXITS:
        what = "an internal error" if code == 3 else (
            f"signal {-code}" if code < 0 else "a code that `una` never gives")
        return None, f"exit {code} ({what})"
    if not text.strip():
        return None, f"exit {code} and no output"
    try:
        doc = json.loads(text)
    except ValueError:
        return None, f"exit {code} and an output that is not JSON"
    schema = doc.get("schema") if isinstance(doc, dict) else None
    kind = schema.split("/", 1)[0] if isinstance(schema, str) else None
    if kind == EXPECTED[command] or (code != 0 and kind == REJECTION and doc.get("diagnostics")):
        # Any document's `diagnostics` is read item by item (`positions`).
        name, needed = ITEMS.get(kind, ("diagnostics", ("code",)) if "diagnostics" in doc else (None, ()))
        if name is not None and not (isinstance(doc.get(name), list) and all(
                isinstance(item, dict) and all(isinstance(item.get(k), str) for k in needed) for item in doc[name])):
            return None, f"exit {code} and a {schema} document whose `{name}` cannot be read"
        return doc, None
    return None, f"exit {code} and a document of schema {schema!r}, not {EXPECTED[command]}"


def error_codes(doc):
    """The codes of the errors of a document's diagnostics, warnings left out (rule 5: "an added
    error")."""
    found = doc.get("diagnostics") if isinstance(doc, dict) else None
    return sorted(d.get("code") for d in found or [] if isinstance(d, dict) and d.get("severity") == "error")


def itaoca(work, floors, mirrors=(), directory=None):
    """A new Itaoca under `work` that holds only `floors` and `mirrors`, as the hunt's drivers
    write them (`spec/30 §14`, Floors and rule 1): `registry/<SHA-256 of the pin>/root-version`,
    and `mirrors.una` with the absolute `file://` URL of each registry in the program's
    `directory`."""
    home = tempfile.mkdtemp(prefix="itaoca-", dir=work)
    for pin, version in floors:
        at = os.path.join(home, "registry", hashlib.sha256(pin.encode()).hexdigest())
        os.makedirs(at)
        with open(os.path.join(at, "root-version"), "w", encoding="utf-8") as f:
            f.write(f"{version}\n")
    if mirrors:
        with open(os.path.join(home, "mirrors.una"), "w", encoding="utf-8") as f:
            f.write("mirrors\n" + "".join(f'  {source}\n    "file://{os.path.realpath(os.path.join(directory, rel))}"\n'
                                          for source, rel in mirrors))
    return home


def error_places(doc):
    """The code and the place, "FILE L:C", of each error of a document's diagnostics."""
    out = []
    for d in (doc.get("diagnostics") if isinstance(doc, dict) else None) or []:
        if isinstance(d, dict) and d.get("severity") == "error":
            at = d.get("primary") if isinstance(d.get("primary"), dict) else {}
            start = at.get("start") if isinstance(at.get("start"), dict) else {}
            out.append((str(d.get("code")), f"{at.get('file')} {start.get('line')}:{start.get('col')}"))
    return out


def run_command(una, command, directory, grants, options=(), home=None):
    args = [una, "--json", *(("ita", "lock", "--check") if command == "lock-check" else (command,)), "."]
    if command == "run":
        args += list(options)
    for grant in grants if command == "run" else ():
        args += ["--grant", grant.replace(CASE_TOKEN, directory)]
    env = dict(os.environ, LC_ALL="C", NO_COLOR="1", **({} if home is None else {"UNA_ITAOCA": home}))
    try:
        proc = subprocess.run(args, cwd=directory, capture_output=True, timeout=TIMEOUTS[command],
                              stdin=subprocess.DEVNULL, env=env)
    except subprocess.TimeoutExpired:
        return None
    text = proc.stdout.decode("utf-8", "replace")
    # The longer spelling first: /private/var/... holds /var/... on macOS.
    for path, token in ((directory, CASE_TOKEN), (home, HOME_TOKEN)):
        for root in sorted({path, os.path.realpath(path)} if path else (), key=len, reverse=True):
            text = text.replace(root, token)
    return proc.returncode, text, proc.stderr.decode("utf-8", "replace")


def outputs(una, program, work, blobs, read=None):
    """Runs every command of a program with one binary in a directory of its own. Returns
    (outputs by command, None), or (None, why) when a wall-clock `unknown` or a time-out remained
    after one re-run (G6 item 5), or when a command gave no `una` document of its kind. `read` reads
    the document of a command that may end with exit code 3, given the command, its exit code and
    its output; by default, that of a case that expects U8001."""
    read = read or functools.partial(internal_error.document, program.internal)
    for attempt in (1, 2):
        directory = tempfile.mkdtemp(prefix="p-", dir=work)
        try:
            for name, blob in program.files:
                path = os.path.join(directory, name)
                os.makedirs(os.path.dirname(path), exist_ok=True)
                with open(path, "wb") as f:
                    f.write(blobs[blob])
            found, unsure = {}, False
            for command in program.commands:
                home = None if program.floors is None else itaoca(
                    work, program.floors, program.mirrors if command == "lock-check" else (), directory)
                try:
                    result = run_command(una, command, directory, program.grants, program.options, home)
                finally:
                    if home is not None:
                        shutil.rmtree(home, ignore_errors=True)
                if result is None:
                    unsure = True
                    break
                doc, problem = read(command, *result[:2]), None
                if doc is None:
                    doc, problem = document(command, *result)
                if problem:
                    return None, f"`una {command}` gave no una document: {problem}"
                if wallclock(doc, command):
                    unsure = True
                    break
                found[command] = (result[0], doc)  # stderr is never compared
            if not unsure:
                return found, None
        finally:
            shutil.rmtree(directory, ignore_errors=True)
    return None, "a wall-clock unknown or a time-out persisted after one re-run"


def normalize(command, result, rules):
    code, doc = result
    doc = project(command, json.loads(json.dumps(doc)))
    for rule_command, segments in rules:
        if rule_command == command:
            remove_field(doc, segments)
    return {"exit": code, "output": doc}


def first_difference(a, b, path=""):
    if type(a) is not type(b):
        return path or "/"
    if isinstance(a, dict):
        if list(a) != list(b):
            return (path or "/") + " (keys)"
        for key in a:
            found = first_difference(a[key], b[key], f"{path}/{key}")
            if found:
                return found
        return None
    if isinstance(a, list):
        for index, (x, y) in enumerate(zip(a, b)):
            found = first_difference(x, y, f"{path}/{index}")
            if found:
                return found
        return None if len(a) == len(b) else f"{path} (length {len(a)} and {len(b)})"
    return None if a == b else (path or "/")


def compare_program(program, base_una, cand_una, rules, work, blobs, functions=(), keep=False):
    """Returns ("same" | "differ" | "added" | "incomplete", detail). `functions` are those that an entry of
    `library.py` names for the edition, and "added" is a program that differs in them alone. With `keep`,
    the detail also has, as `whole`, the outputs of both binaries and the places of their errors."""
    if program.previous is not None:
        why, base, cand = previous_error.judge(
            program, lambda which, p, read: outputs(base_una if which == "previous" else cand_una, p, work, blobs, read),
            lambda command, code, text: previous_error.document(
                program.previous.error, (EXPECTED[command], REJECTION), command, code, text),
            lambda command, result: normalize(command, result, rules))
        if why:
            return "incomplete", why
        base_why = cand_why = None
    else:
        base, base_why = outputs(base_una, program, work, blobs)
        cand, cand_why = outputs(cand_una, program, work, blobs)
    if base_why or cand_why:
        return "incomplete", "; ".join(f"{n}: {w}" for n, w in (("previous", base_why), ("candidate", cand_why))
                                       if w)
    if internal_error.one_sided(program.internal, base, cand):
        return "incomplete", "the internal error (U8001) that the case expects is not given by every command of both"
    # Whether the exception of internal_error.py was used: some command ended with exit code 3.
    internal = internal_error.used(program.internal, base, cand)
    a = {c: normalize(c, base[c], rules) for c in program.commands}
    b = {c: normalize(c, cand[c], rules) for c in program.commands}
    errors = {"base": error_codes(base["check"][1]), "candidate": error_codes(cand["check"][1])}
    places = {"base": error_places(base["check"][1]), "candidate": error_places(cand["check"][1])}
    whole = {"whole": {"base": a, "candidate": b, "places": places}} if keep else {}
    core, taken = library.take_out(a.get("core"), b.get("core"), functions)
    if taken:
        b = dict(b, core=core)
    whole["taken"] = taken
    for command in program.commands:
        if json.dumps(a[command]) != json.dumps(b[command]):
            where = first_difference(a[command], b[command]) or "/"
            return "differ", {"command": command, "at": where, "base": a, "candidate": b, "errors": errors,
                              "places": places, "internal": internal, **whole}
    if program.unrun and (base["check"][0] == 0 or cand["check"][0] == 0):
        return "incomplete", program.unrun
    return "added" if taken else "same", {"internal": internal, **whole}


def commands_for(source, expect):
    """The commands that a program calls for, its grants (with `$CASE` for its directory) and the
    options of its `una run`. For a package, `expect` is what its manifest declares to run
    (`run_section`)."""
    commands = ["check", "obligations", "report", "core"]
    grants, options = [], []
    if source == "conformance":
        # A directive of a directory case follows its file's name; a loose case's has none.
        lines = [re.sub(r"^.*?\.una: ", "", line) for line in expect[0]] + list(expect[1])
        runtime_error = any(line.startswith("expect: error U6") for line in lines)
        outputs_ = any(line.startswith("expect: run-output ") for line in lines)
        for line in lines:
            if line.startswith("grant: "):
                spec = line[len("grant: "):]
                if spec.startswith("keys:"):
                    spec = "keys:" + CASE_TOKEN + "/" + spec[len("keys:"):]
                elif spec.startswith("files:") and ":" in spec[len("files:"):]:
                    path, modes = spec[len("files:"):].rsplit(":", 1)
                    spec = f"files:{CASE_TOKEN}/{path}:{modes}"
                grants.append(spec)
        if outputs_ or grants or runtime_error:
            commands.append("run")
        if any(line.startswith(("expect: test-pass", "expect: test-fail")) for line in lines):
            commands.append("test")
    elif source == "std":
        if expect not in ("serve", "unread"):
            commands.append("run")
            grants.append("console")
    elif source in ("examples", "hunt-corpus"):
        if expect in ("entry", "drive"):
            # G6 item 3: `una run` too, under the grants the manifest declares, on the virtual
            # clock (ADR 0116), so a `clock` grant reads the same time in both binaries.
            commands.append("run")
            options.append("--virtual-time")
            if expect == "drive":
                # A driver never ends by itself (`spec/26 §2`).
                options += ["--stop-after-iterations", str(DRIVEN_ITERATIONS)]
        if source == "examples":
            commands.append("test")
    return tuple(commands), tuple(grants), tuple(options)


def run_section(ita, toml=None):
    """What a package's manifest declares to run, "serve", "entry", "drive" or None, as
    `manifest.runs` reads it; "unread", and why, when it cannot: (what, why)."""
    try:
        return manifest.runs(ita, toml), None
    except manifest.Unread as error:
        return "unread", str(error)


def unrun(expect, why):
    """Why the gate does not make the run of a package, or None."""
    if expect == "serve":
        return "it serves (`serve`), so `una run` would listen on the network: its run is missing (#3389)"
    if expect == "unread":
        return f"the gate cannot read what its manifest runs ({why}): its run is missing"
    return None


def packages(tree, prefix, depth, manifest_edition):
    """The packages `depth` levels below `prefix`: path -> (edition, files, run section, why it
    cannot be read). A manifest below `prefix` that is in none of them stops the gate, since its
    package would be compared by nobody."""
    found = collections.defaultdict(dict)
    roots = set()
    for path in tree.blobs:
        if not path.startswith(prefix + "/"):
            continue
        parts = path[len(prefix) + 1:].split("/")
        if len(parts) == depth + 1 and parts[-1] in ("ita.una", "una.toml"):
            roots.add("/".join(parts[:depth]))
    for path, blob in tree.blobs.items():
        if not path.startswith(prefix + "/"):
            continue
        parts = path[len(prefix) + 1:].split("/")
        root = "/".join(parts[:depth])
        if root in roots and len(parts) > depth:
            found[root]["/".join(parts[depth:])] = blob
        elif parts[-1] in ("ita.una", "una.toml"):
            raise manifest.Unread(f"{path} is not {depth} levels below {prefix}, so its package is in no corpus")
    out = {}
    for root, files in found.items():
        where = f"{prefix}/{root}"
        ita = tree.read(f"{where}/ita.una") if "ita.una" in files else None
        toml = tree.read(f"{where}/una.toml") if "una.toml" in files else None
        edition = manifest_edition((toml or b"").decode("utf-8", "replace"),
                                   None if ita is None else ita.decode("utf-8", "replace"), where)
        out[where] = (edition, tuple(sorted(files.items())),
                      *run_section(ita, toml))
    return out


def corpus(base, cand, scope, cases, manifest_edition, excluded, previous=None):
    """The programs of G6 item 2 read from the two revisions, each once per distinct set of files.
    `excluded` collects the programs, and the parts of the corpus, that the gate cannot compare:
    (program, why), and `previous` maps the (case, edition) of an entry that names an internal error
    of the previous release to its fields (`previous_error.py`)."""
    programs = []

    def program_of(case):
        commands, grants, options = commands_for("conformance", case.expect)
        return Program("conformance", "tests/conformance/" + case.path, case.edition, "candidate", case.files,
                       commands, grants, options)

    def add(source, path, versions):
        # versions: [(revision, edition, files, expect, why unread)], at most one per revision
        present = [v for v in versions if v is not None and v[1] in scope]
        if len(present) == 2 and present[0][2] == present[1][2] and present[0][1] == present[1][1]:
            present = [("both",) + present[1][1:]]
        for revision, edition, files, expect, why in present:
            commands, grants, options = commands_for(source, expect)
            asked = None
            if source == "conformance" and revision != "base":
                asked = previous_error.request(previous or {}, path.split("/", 2)[2], base, old, new, program_of)
            programs.append(Program(source, path, edition, revision, files, commands, grants, options,
                                    unrun=None if path in servers.SERVERS else unrun(expect, why), internal=internal_error.expected(source, expect), previous=asked))

    old, new = cases(base), cases(cand)
    for path in sorted(set(old) | set(new)):
        versions = []
        for revision, table in (("base", old), ("candidate", new)):
            case = table.get(path)
            if case is not None and case.files and case.files[0][0] != "":
                versions.append((revision, case.edition, case.files, case.expect, None))
                continue
            versions.append(None)
            if case is not None and case.edition in scope:
                excluded.append((Program("conformance", "tests/conformance/" + path, case.edition, revision, (), (), ()),
                                 "a loose case of a compared edition: stage 2 has no run of one"))
        add("conformance", "tests/conformance/" + path, versions)
    for source, prefix, depth in PACKAGE_SOURCES:
        a, b = packages(base, prefix, depth, manifest_edition), packages(cand, prefix, depth, manifest_edition)
        for path in sorted(set(a) | set(b)):
            versions = [None if path not in t else (rev, *t[path]) for rev, t in (("base", a), ("candidate", b))]
            add(source, path, versions)
        for revision, table in (("base", a), ("candidate", b)):
            if not any(found[0] in scope for found in table.values()):
                excluded.append((Program(source, prefix, "-", revision, (), (), ()),
                                 "it has no package of a compared edition: this part of the corpus is missing"))
    return programs


def run_differential(base, cand, scope, cases, manifest_edition, base_una, cand_una, jobs, log,
                     volatile=VOLATILE, extra=((), {}), previous=None, functions=None, versions=None, taken=None):
    """Runs the differential on the corpus of the two revisions and on `extra`, programs made
    otherwise and the bytes of their files by id (`hunt_slice.py`); `previous` is that of `corpus`.
    `functions` maps an edition to those of its entry of `library.py`, and `taken` counts there, by edition,
    the programs by whether they differ in that alone and by what the entry took out. `versions` maps the (path, edition) of each case with an entry of
    `encoding.py` to a dict, which gets the outputs on each of its versions, by revision.
    Returns (differences,
    incomplete, counts), where differences and incomplete are lists of (program, detail) and
    counts maps an edition to its number of programs."""
    rules, digest = read_volatile(volatile)
    log.append(f"differential: volatile list {os.path.relpath(volatile, os.path.dirname(os.path.dirname(HERE)))} "
               f"sha256 {digest}, {len(rules)} fields")
    excluded = []
    programs = corpus(base, cand, scope, cases, manifest_edition, excluded, previous)
    log += [f"differential: not run with `una run`: {p.path} ({p.revision}): {p.unrun}" for p in programs if p.unrun]
    serving = {p.path for p in programs if p.unrun}
    for source, _, _ in PACKAGE_SOURCES:
        idle = sorted({p.path for p in programs
                       if p.source == source and "run" not in p.commands and p.path not in serving})
        if idle:
            log.append(f"differential: no `una run` called for ({source}): {len(idle)}: " + ", ".join(idle))
    programs += extra[0]
    counts = collections.Counter(p.edition for p in programs)
    by_source = collections.Counter(p.source for p in programs)
    log.append("differential: programs per edition: "
               + (", ".join(f"{e}: {n}" for e, n in sorted(counts.items())) or "none")
               + "; per source: " + ", ".join(f"{s}: {n}" for s, n in sorted(by_source.items())))
    # The blobs of every program, read once from each revision.
    blobs = dict(extra[1])
    for tree, rev in ((base, "base"), (cand, "candidate")):
        wanted = {}
        for p in programs[:len(programs) - len(extra[0])]:
            if p.revision in (rev, "both") and (p.revision != "both" or rev == "candidate"):
                prefix = p.path
                for name, blob in p.files:
                    wanted[blob] = f"{prefix}/{name}"
        content = tree.read_many(sorted(set(wanted.values())))
        for blob, path in wanted.items():
            blobs[blob] = content[path]
    differences, incomplete, internal = [], list(excluded), []
    with tempfile.TemporaryDirectory(prefix="preview-differential-") as work:
        with concurrent.futures.ThreadPoolExecutor(max_workers=max(1, jobs)) as pool:
            functions, versions, taken = functions or {}, versions or {}, {} if taken is None else taken
            futures = {pool.submit(compare_program, p, base_una, cand_una, rules, work, blobs,
                                   functions.get(p.edition, ()), (p.path, p.edition) in versions): p
                       for p in programs}
            started, done = time.monotonic(), 0
            for future in concurrent.futures.as_completed(futures):
                done += 1
                if done % 250 == 0:
                    print(f"differential: {done} of {len(programs)} programs, "
                          f"{time.monotonic() - started:.0f} s", file=sys.stderr, flush=True)
                program = futures[future]
                verdict, detail = future.result()
                if verdict != "incomplete" and detail["internal"]:
                    internal.append(f"{program.path} ({program.revision})")
                if verdict != "incomplete" and detail["taken"]:
                    taken.setdefault(program.edition, collections.Counter())[(verdict == "added", detail["taken"])] += 1
                if verdict != "incomplete" and "whole" in detail:
                    versions[(program.path, program.edition)][program.revision] = detail["whole"]
                if verdict == "differ":
                    differences.append((program, detail))
                elif verdict == "incomplete":
                    incomplete.append((program, detail))
    log += [f"differential: compared by its expected internal error U8001: {name}" for name in sorted(internal)]
    differences.sort(key=lambda x: (x[0].path, x[0].revision))
    incomplete.sort(key=lambda x: (x[0].path, x[0].revision))
    return differences, incomplete, counts
