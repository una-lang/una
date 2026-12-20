"""The second stage of the preview gate: the cross-release differential of ADR 0144 G6.

Two binaries, the previous release's `una` and the candidate's, run on one corpus, and their
outputs are compared byte for byte after the volatile fields of `volatile.txt` (beside this file)
are removed (ADR 0144 G6 items 1 to 3, change C1; ADR 0121, amendment of 2026-12-10, item 3).

The corpus (G6 item 2), read from git at the previous release's tag and at the candidate:
  - the conformance cases of these editions at both revisions (`tests/conformance`);
  - the packages of `examples/`;
  - the packages of `docs/std/examples/`;
  - the hunt's regression corpus (`scripts/security-hunt/fixtures/corpus`).
A program is identified by its files: a path whose files are byte-identical at both revisions is
one program; otherwise its version at each revision is a program of its own. Each program runs
under both binaries, so a new program passes only when both give the same output on it (G6,
"What holds").

What is compared, per program and binary (G6 item 3): `una --json check` (each diagnostic's
code and primary position, never its message), `una --json obligations` (each obligation's
identity and status), `una --json report` and `una --json core` (whole, minus the volatile
fields), and, where the program calls for them, `una --json run` (status, output, failure,
trace) and `una --json test`. The exit code of each command is compared too.

Solver time (G6 item 5): a program for which a binary reports an `unknown` with reason
`wallclock`, or whose command runs out of the gate's own time limit, is run once more with that
binary; if it persists, the program is INCOMPLETE, never compared and never "no change".

Cost: O(p) for p programs, times two binaries: each program is written to disk twice, each
command runs once per binary (twice for an INCOMPLETE retry), and the comparison is linear in
the size of the outputs. Programs run in parallel, `jobs` at a time.
"""

import collections
import concurrent.futures
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
VOLATILE = os.path.join(HERE, "volatile.txt")
COMMANDS = ("check", "obligations", "report", "core", "run", "test")
TIMEOUTS = {"check": 300, "obligations": 300, "report": 300, "core": 120, "run": 120, "test": 300}
PACKAGE_SOURCES = (
    # (source, prefix, depth): a package is a directory `depth` levels below `prefix` that holds
    # `ita.una` or `una.toml`.
    ("examples", "examples", 1),
    ("std", "docs/std/examples", 2),
    ("hunt-corpus", "scripts/security-hunt/fixtures/corpus", 1),
)
CASE_TOKEN = "$CASE"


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
    return doc


Program = collections.namedtuple("Program", "source path edition revision files commands grants")


def wallclock(text):
    return '"wallclock"' in text


def run_command(una, command, directory, grants):
    args = [una, "--json", command, "."]
    for grant in grants if command == "run" else ():
        args += ["--grant", grant.replace(CASE_TOKEN, directory)]
    env = dict(os.environ, LC_ALL="C", NO_COLOR="1")
    try:
        proc = subprocess.run(args, cwd=directory, capture_output=True, timeout=TIMEOUTS[command],
                              stdin=subprocess.DEVNULL, env=env)
    except subprocess.TimeoutExpired:
        return None
    text = proc.stdout.decode("utf-8", "replace")
    # The longer spelling first: /private/var/... holds /var/... on macOS.
    for root in sorted({directory, os.path.realpath(directory)}, key=len, reverse=True):
        text = text.replace(root, CASE_TOKEN)
    return proc.returncode, text


def outputs(una, program, work, blobs):
    """Runs every command of a program with one binary in a directory of its own. Returns
    (outputs by command, persistent) where persistent says that a wall-clock `unknown` or a
    time-out remained after one re-run (G6 item 5)."""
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
                result = run_command(una, command, directory, program.grants)
                if result is None or wallclock(result[1]):
                    unsure = True
                    break
                found[command] = result
            if not unsure:
                return found, False
        finally:
            shutil.rmtree(directory, ignore_errors=True)
    return None, True


def normalize(command, result, rules):
    code, text = result
    try:
        doc = json.loads(text)
    except ValueError:
        doc = {"stdout": text}
    doc = project(command, doc)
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


def compare_program(program, base_una, cand_una, rules, work, blobs):
    """Returns ("same" | "differ" | "incomplete", detail)."""
    base, base_unsure = outputs(base_una, program, work, blobs)
    cand, cand_unsure = outputs(cand_una, program, work, blobs)
    if base_unsure or cand_unsure:
        which = " and ".join(n for n, u in (("previous", base_unsure), ("candidate", cand_unsure)) if u)
        return "incomplete", f"a wall-clock unknown or a time-out persisted after one re-run ({which})"
    a = {c: normalize(c, base[c], rules) for c in program.commands}
    b = {c: normalize(c, cand[c], rules) for c in program.commands}
    for command in program.commands:
        if json.dumps(a[command]) != json.dumps(b[command]):
            where = first_difference(a[command], b[command]) or "/"
            return "differ", {"command": command, "at": where, "base": a, "candidate": b}
    return "same", None


def commands_for(source, expect):
    """The commands that a program calls for, and its grants (with `$CASE` for its directory)."""
    commands = ["check", "obligations", "report", "core"]
    grants = []
    if source == "conformance":
        lines = [line.split(": ", 1)[1] if ": " in line else line for line in expect[0]] + list(expect[1])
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
        commands.append("run")
        grants.append("console")
    elif source == "examples":
        commands.append("test")
    return tuple(commands), tuple(grants)


def packages(tree, prefix, depth, manifest_edition):
    """The packages `depth` levels below `prefix`: path -> (edition, files)."""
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
        if root in roots and len(parts) > depth and not any(p.startswith(".") for p in parts):
            found[root]["/".join(parts[depth:])] = blob
    out = {}
    for root, files in found.items():
        where = f"{prefix}/{root}"
        ita = tree.read(f"{where}/ita.una") if "ita.una" in files else None
        toml = tree.read(f"{where}/una.toml") if "una.toml" in files else None
        edition = manifest_edition((toml or b"").decode("utf-8", "replace"),
                                   None if ita is None else ita.decode("utf-8", "replace"), where)
        out[where] = (edition, tuple(sorted(files.items())))
    return out


def corpus(base, cand, scope, cases, manifest_edition):
    """The programs of G6 item 2, each once per distinct set of files."""
    programs = []

    def add(source, path, versions):
        # versions: [(revision, edition, files, expect)], at most one per revision
        present = [v for v in versions if v is not None and v[1] in scope]
        if len(present) == 2 and present[0][2] == present[1][2] and present[0][1] == present[1][1]:
            present = [("both",) + present[1][1:]]
        for revision, edition, files, expect in present:
            commands, grants = commands_for(source, expect)
            programs.append(Program(source, path, edition, revision, files, commands, grants))

    old, new = cases(base), cases(cand)
    for path in sorted(set(old) | set(new)):
        versions = []
        for revision, table in (("base", old), ("candidate", new)):
            case = table.get(path)
            if case is not None and case.files and case.files[0][0] != "":
                versions.append((revision, case.edition, case.files, case.expect))
            else:
                versions.append(None)
        add("conformance", "tests/conformance/" + path, versions)
    for source, prefix, depth in PACKAGE_SOURCES:
        a, b = packages(base, prefix, depth, manifest_edition), packages(cand, prefix, depth, manifest_edition)
        for path in sorted(set(a) | set(b)):
            versions = [None if path not in t else (rev, t[path][0], t[path][1], ((), ()))
                        for rev, t in (("base", a), ("candidate", b))]
            add(source, path, versions)
    return programs


def run_differential(base, cand, scope, cases, manifest_edition, base_una, cand_una, jobs, log,
                     volatile=VOLATILE):
    """Runs the differential. Returns (differences, incomplete, counts), where differences and
    incomplete are lists of (program, detail) and counts maps an edition to its number of
    programs."""
    rules, digest = read_volatile(volatile)
    log.append(f"differential: volatile list {os.path.relpath(volatile, os.path.dirname(os.path.dirname(HERE)))} "
               f"sha256 {digest}, {len(rules)} fields")
    programs = corpus(base, cand, scope, cases, manifest_edition)
    counts = collections.Counter(p.edition for p in programs)
    by_source = collections.Counter(p.source for p in programs)
    log.append("differential: programs per edition: "
               + (", ".join(f"{e}: {n}" for e, n in sorted(counts.items())) or "none")
               + "; per source: " + ", ".join(f"{s}: {n}" for s, n in sorted(by_source.items())))
    # The blobs of every program, read once from each revision.
    blobs = {}
    for tree, rev in ((base, "base"), (cand, "candidate")):
        wanted = {}
        for p in programs:
            if p.revision in (rev, "both") and (p.revision != "both" or rev == "candidate"):
                prefix = p.path
                for name, blob in p.files:
                    wanted[blob] = f"{prefix}/{name}"
        content = tree.read_many(sorted(set(wanted.values())))
        for blob, path in wanted.items():
            blobs[blob] = content[path]
    differences, incomplete = [], []
    with tempfile.TemporaryDirectory(prefix="preview-differential-") as work:
        with concurrent.futures.ThreadPoolExecutor(max_workers=max(1, jobs)) as pool:
            futures = {pool.submit(compare_program, p, base_una, cand_una, rules, work, blobs): p
                       for p in programs}
            started, done = time.monotonic(), 0
            for future in concurrent.futures.as_completed(futures):
                done += 1
                if done % 250 == 0:
                    print(f"differential: {done} of {len(programs)} programs, "
                          f"{time.monotonic() - started:.0f} s", file=sys.stderr, flush=True)
                program = futures[future]
                verdict, detail = future.result()
                if verdict == "differ":
                    differences.append((program, detail))
                elif verdict == "incomplete":
                    incomplete.append((program, detail))
    differences.sort(key=lambda x: (x[0].path, x[0].revision))
    incomplete.sort(key=lambda x: (x[0].path, x[0].revision))
    return differences, incomplete, counts
