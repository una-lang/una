"""The hunt's fixed slice, a part of the preview gate's corpus (ADR 0144 G6 item 2, #2888).

The slice is what the `hunt` gate generates in its fixed, seeded run: the programs of
`scripts/security-hunt/hunt/gate.py` and those of family V (`verified.py`), for the editions the
preview gate compares. The preview gate asks another question than the `hunt` gate: not whether a
program's verdict is right, but whether two releases of `una` treat it alike.

Like every other part of the corpus, it is read from git at both revisions: the generators of the
previous release's tag and those of the candidate each generate their slice, in a process of
their own, and the gate runs the union. So a generator that stops making a program does not take
it out of the comparison before the next release. When both revisions hold the same generators,
they run once.

Programs with the same files, edition and root-version floors are one program, named by the first
of its names: running it twice would compare the same thing twice.

The candidate's slice is pinned (`PINNED`): its number of programs, of distinct ones, and the
SHA-256 over the sorted lines `<name> <digest of the files> <floors>`. A slice that is not the pinned one,
cannot be generated, or is absent at a revision is a part of the corpus that is missing, so the
gate is INCOMPLETE, never PASS. A change of the generators changes the pin in the same pull
request (`python3 -B scripts/preview-gate/hunt_slice.py --print` prints the new one).

Every program runs with an Itaoca of its own (`UNA_ITAOCA`) that holds only its floors, as the
hunt's own drivers run it, so nothing on the machine decides a verdict.

Cost: O(p) for the p programs generated, once per distinct version of the generators.
"""

import base64
import collections
import hashlib
import io
import json
import os
import subprocess
import sys
import tarfile
import tempfile

GENERATORS = "scripts/security-hunt"
PART = "the hunt's fixed slice (ADR 0144 G6 item 2)"
PINNED = {
    "programs": 1768,
    "distinct": 985,
    "sha256": "b40b684e3f4ce6c36a585abd0a363336c0d97e3b773dd9ee2d3952a30a961348",
}
TIMEOUT = 600


class SliceError(Exception):
    """A slice that cannot be generated or is not the pinned one: never a PASS."""


def emit(directory, scope):
    """Generates the slice with the generators in `directory`. Runs in a process of its own, since
    two revisions of the package `hunt` cannot be loaded in one."""
    sys.path.insert(0, directory)
    from hunt import gate, verified
    rows = []
    for p in gate.programs() + verified.programs():
        if p.edition in scope:
            files = {name: base64.b64encode(t if isinstance(t, bytes) else t.encode("utf-8")).decode("ascii")
                     for name, t in p.files.items()}
            rows.append({"name": p.name, "edition": p.edition, "digest": p.digest(), "files": files,
                         "floors": {pin: str(version) for pin, version in p.floors.items()}})
    return rows


def generate(directory, scope):
    """The rows of `emit`, checked."""
    try:
        proc = subprocess.run([sys.executable, "-I", "-B", os.path.abspath(__file__), "--emit", directory,
                               *sorted(scope)], capture_output=True, timeout=TIMEOUT, stdin=subprocess.DEVNULL)
    except subprocess.TimeoutExpired:
        raise SliceError(f"its generators did not end in {TIMEOUT} s") from None
    if proc.returncode != 0:
        last = (proc.stderr.decode("utf-8", "replace").strip().splitlines() or ["no message"])[-1]
        raise SliceError(f"its generators failed: {last[:300]}")
    rows = json.loads(proc.stdout)
    if len({r["name"] for r in rows}) != len(rows):
        raise SliceError("two of its programs have one name")
    for row in rows:
        for name in row["files"]:
            if name.startswith("/") or ".." in name.split("/"):
                raise SliceError(f"{row['name']} has a file outside its package: {name}")
    return rows


def key(row):
    """What makes two programs one: their files, edition and floors."""
    return (row["edition"], tuple(sorted(row["files"].items())), tuple(sorted(row["floors"].items())))


def measure(rows):
    """What `PINNED` pins, of `rows`."""
    lines = "".join(sorted(f"{r['name']} {r['digest']} {json.dumps(r['floors'], sort_keys=True)}\n" for r in rows))
    return {"programs": len(rows), "distinct": len({key(r) for r in rows}),
            "sha256": hashlib.sha256(lines.encode("utf-8")).hexdigest()}


def at_revision(repo, commit, scope):
    """The slice of the generators at `commit`, extracted from git."""
    proc = subprocess.run(["git", "-C", repo, "archive", "--format=tar", commit, GENERATORS], capture_output=True)
    if proc.returncode != 0:
        raise SliceError(f"{commit} has no {GENERATORS}")
    with tempfile.TemporaryDirectory(prefix="preview-hunt-") as work:
        with tarfile.open(fileobj=io.BytesIO(proc.stdout)) as tar:
            tar.extractall(work, filter="data")
        return generate(os.path.join(work, GENERATORS), scope)


def has_entry(files):
    """Whether the program's manifest names an entry, so that `una run` has something to run."""
    text = files.get("ita.una") or files.get("una.toml") or b""
    return any(line.strip().startswith(b"entry") for line in text.splitlines())


def union(old, new):
    """The distinct programs of the two slices: [(revision, row, number of names)], in the order of
    their names. `old` is None when both revisions hold the same generators."""
    found = collections.OrderedDict()
    for revision, rows in (("base", old), ("candidate", new)):
        for row in sorted(rows or (), key=lambda r: r["name"]):
            at = found.setdefault(key(row), {"in": set(), "row": row, "names": set()})
            at["in"].add(revision)
            at["names"].add(row["name"])
    both = {"base", "candidate"}
    return sorted((("both" if old is None or at["in"] == both else min(at["in"]), at["row"], len(at["names"]))
                   for at in found.values()), key=lambda x: (x[1]["name"], x[0]))


def programs(base, cand, scope, log, make, pinned=None):
    """The slice for the differential: (programs, contents, parts missing). `make` builds a program
    of `differential.py`; `contents` maps a file's id to its bytes."""
    pinned = PINNED if pinned is None else pinned
    trees = [sorted((p, b) for p, b in t.blobs.items() if p.startswith(GENERATORS + "/")) for t in (base, cand)]
    slices = []
    for which, tree, listing in (("previous release", base, trees[0]), ("candidate", cand, trees[1])):
        if which == "previous release" and listing == trees[1]:
            slices.append(None)
            continue
        try:
            rows = at_revision(tree.repo, tree.commit, scope)
            if which == "candidate" and measure(rows) != pinned:
                raise SliceError(f"it is {measure(rows)}, and scripts/preview-gate/hunt_slice.py pins {pinned}")
        except SliceError as error:
            return [], {}, (f"{PART}: at the {which}, {error}",)
        slices.append(rows)
    out, contents = [], {}
    total = union(*slices)
    for revision, row, _ in total:
        files, plain = [], {}
        for name, text in sorted(row["files"].items()):
            data = base64.b64decode(text)
            blob = "hunt:" + hashlib.sha256(data).hexdigest()
            contents[blob], plain[name] = data, data
            files.append((name, blob))
        commands = ("check", "obligations", "report", "core") + (("run",) if has_entry(plain) else ())
        out.append(make("hunt-slice", "hunt/" + row["name"], row["edition"], revision, tuple(files), commands,
                        (), (), tuple(sorted(row["floors"].items()))))
    m = measure(slices[1])
    log.append(f"the hunt's fixed slice: {m['programs']} programs at the candidate, {m['distinct']} distinct, sha256 "
               f"{m['sha256']}, as pinned; " + ("the previous release has the same generators" if slices[0] is None
               else f"{len(slices[0])} at the previous release, sha256 {measure(slices[0])['sha256']}")
               + f"; {len(out)} compared")
    return out, contents, ()


def self_test(results, make):
    """The tests of this module, appended to the gate's own self-test: (name, ok, detail)."""
    here = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
    scope = {"0.3", "0.4", "0.5"}

    def add(name, ok, detail=""):
        results.append(("hunt slice: " + name, bool(ok), [str(detail)]))

    rows = generate(os.path.join(here, GENERATORS), scope)
    add("the generators of this checkout make the pinned slice", measure(rows) == PINNED, measure(rows))
    counts = collections.Counter(r["edition"] for r in rows)
    add("it has programs of every edition compared", set(counts) == scope, dict(counts))
    add("it has a program with root-version floors", any(r["floors"] for r in rows))
    changed = [dict(rows[0], digest="0" * 64)] + rows[1:]
    add("a program with other files is not the pinned slice", measure(changed) != PINNED)
    floored = [dict(r, floors={pin: "99" for pin in r["floors"]}) for r in rows]
    add("a program with another floor is not the pinned slice", measure(floored) != PINNED)
    add("a program less is not the pinned slice", measure(rows[1:]) != PINNED)

    def row(name, text, edition="0.4", floors=None):
        return {"name": name, "edition": edition, "digest": hashlib.sha256(text.encode()).hexdigest(),
                "files": {"ita.una": base64.b64encode(text.encode()).decode()}, "floors": floors or {}}
    a, twin, b, c = row("a", "x"), row("a2", "x"), row("b", "y"), row("c", "z")
    found = [(rev, r["name"], n) for rev, r, n in union([a, b], [a, twin, c])]
    add("the union keeps a program that only the previous release generates, and joins equal ones",
        found == [("both", "a", 2), ("base", "b", 1), ("candidate", "c", 1)], found)
    add("programs that differ in edition or floors stay apart",
        len(union(None, [a, row("d", "x", "0.5"), row("e", "x", floors={"p": "1"})])) == 3)

    with tempfile.TemporaryDirectory(prefix="hunt-slice-") as repo:
        env = dict(os.environ, GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1", GIT_AUTHOR_NAME="t",
                   GIT_AUTHOR_EMAIL="t@example.invalid", GIT_COMMITTER_NAME="t",
                   GIT_COMMITTER_EMAIL="t@example.invalid")

        def git(*args):
            return subprocess.run(["git", "-C", repo, *args], check=True, env=env, capture_output=True).stdout.decode()

        def commit(texts, broken=False):
            hunt = os.path.join(repo, GENERATORS, "hunt")
            os.makedirs(hunt, exist_ok=True)
            program = ("import hashlib\nclass P:\n    def __init__(self, n, t):\n"
                       "        self.name, self.edition, self.files, self.floors = n, '0.4', {'ita.una': t}, {}\n"
                       "    def digest(self):\n        return hashlib.sha256(self.files['ita.una'].encode()).hexdigest()\n")
            for name, body in (("__init__", ""), ("p", program), ("verified", "def programs():\n    return []\n"),
                               ("gate", "raise ValueError('no form')\n" if broken else "from .p import P\ndef programs():\n"
                                f"    return [P(n, t) for n, t in {sorted(texts.items())!r}]\n")):
                with open(os.path.join(hunt, name + ".py"), "w", encoding="utf-8") as f:
                    f.write(body)
            git("add", "-A")
            git("commit", "-q", "--allow-empty", "-m", "c")
            return tree()

        def tree():
            head = git("rev-parse", "HEAD").strip()
            listing = git("ls-tree", "-r", "HEAD").splitlines()
            return collections.namedtuple("T", "repo commit blobs")(
                repo, head, {line.split("\t")[1]: line.split()[2] for line in listing})
        git("init", "-q", "-b", "main")
        git("commit", "-q", "--allow-empty", "-m", "empty")
        empty = tree()
        old, new = commit({"a": "ita a", "b": "ita b"}), commit({"a": "ita a", "c": "ita c\nrun\n  entry m\n"})
        broken = commit({}, broken=True)
        pins = measure(at_revision(repo, new.commit, {"0.4"}))
        log = []
        out, contents, lacks = programs(old, new, {"0.4"}, log, make, pins)
        add("each revision's own generators run, and the union is compared",
            not lacks and [(p.path, p.revision) for p in out]
            == [("hunt/a", "both"), ("hunt/b", "base"), ("hunt/c", "candidate")], (out, lacks))
        add("only a program with an entry runs", [("run" in p.commands) for p in out] == [False, False, True], out)
        add("every file of a program has its contents", all(blob in contents for p in out for _, blob in p.files))
        for name, args, want in (
                ("a slice that is not the pinned one is missing from the corpus", (old, new, PINNED), "pins"),
                ("a candidate with no generators has no slice", (old, empty, pins), "has no"),
                ("a previous release with no generators has no slice", (empty, new, pins), "has no"),
                ("generators that fail give no slice", (old, broken, pins), "no form")):
            out, _, lacks = programs(args[0], args[1], {"0.4"}, [], make, args[2])
            add(name, not out and lacks and lacks[0].startswith(PART) and want in lacks[0], lacks)
        same = programs(new, new, {"0.4"}, log, make, pins)[0]
        add("the same generators at both revisions run once", {p.revision for p in same} == {"both"}, same)


if __name__ == "__main__":
    if sys.argv[1:2] == ["--emit"]:
        json.dump(emit(sys.argv[2], set(sys.argv[3:])), sys.stdout)
    elif sys.argv[1:] == ["--print"]:
        root = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
        print(json.dumps(measure(generate(os.path.join(root, GENERATORS), {"0.3", "0.4", "0.5"})), indent=4))
    else:
        sys.exit("usage: hunt_slice.py --print")
