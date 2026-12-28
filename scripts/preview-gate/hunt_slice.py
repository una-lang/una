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

Both slices are pinned, per edition: the number of programs, of distinct ones, and the SHA-256 over
the sorted lines `<name> <digest of the files> <floors, command and mirrors>`. The candidate's pin
is `PINNED`; the previous release's is the `PINNED` of its own tag, or `RELEASES` for a tag that has
none. A slice that is not the pinned one, cannot be generated, or is absent at a revision is a part
of the corpus that is missing, so the gate is INCOMPLETE, never PASS. A change of the generators
changes the pin in the same pull request (`python3 -B scripts/preview-gate/hunt_slice.py --print`
prints the new one, for every edition from `0.3` on that the generators use).

Every program runs with an Itaoca of its own (`UNA_ITAOCA`), as in the hunt's drivers, so nothing on
the machine decides a verdict. It holds only the program's floors. A program that the hunt judges
by `una ita lock --check` (family Y's resolution forms) runs that command too, with an Itaoca that
lists its registries as mirrors. The other commands are those of every program of the corpus
(`una check` in full, where the hunt runs `--tier 0`), and they run outside the hunt's sandbox.

The generators run in their temporary directory, with an environment that holds none of the gate's
variables.

Cost: O(p) for the p programs generated, once per distinct version of the generators.
"""

import ast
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

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))  # `-I` leaves it out
import manifest  # noqa: E402

GENERATORS = "scripts/security-hunt"
PART = "the hunt's fixed slice (ADR 0144 G6 item 2)"
FILE = "scripts/preview-gate/hunt_slice.py"
PINNED = {
    "0.3": {"programs": 7057, "distinct": 1394,
            "sha256": "d9e1a9c7b1236ae2fdcf0af8857da56e5577403a0883a58ad504eeaa83fed1c1"},
    "0.4": {"programs": 356, "distinct": 253,
            "sha256": "c73a65cbc750dd6332a614d68f7889782708e5582f01756f0d9d4aa0c932d898"},
    "0.5": {"programs": 138, "distinct": 101,
            "sha256": "fed998dbd23f56441bd27290af5451b4fd4df4d51dc239a286bb4b5397cbca76"},
}
# The slices of the releases whose tag has no `PINNED` by edition, by the tag's commit: `v0.5.7`.
RELEASES = {
    "033caacee0a950efd931f30b735a7d50d2b4ae5c": {
        "0.3": {"programs": 1274, "distinct": 632,
                "sha256": "6f3172e987e2b2e5107be81c6eafccf73d1f968855fcd639af3092d276ffd568"},
        "0.4": {"programs": 356, "distinct": 253,
                "sha256": "c73a65cbc750dd6332a614d68f7889782708e5582f01756f0d9d4aa0c932d898"},
        "0.5": {"programs": 138, "distinct": 101,
                "sha256": "fed998dbd23f56441bd27290af5451b4fd4df4d51dc239a286bb4b5397cbca76"},
    },
}
STABLE = ("0.1", "0.2")  # never compared (ADR 0144 G6)
TIMEOUT = 600


class SliceError(Exception):
    """A slice that cannot be generated or is not the pinned one: never a PASS."""


def emit(directory, scope):
    """Generates the slice with the generators in `directory`: the programs of the editions of
    `scope`, or, when it is empty, of every edition but the stable ones. Runs in a process of its
    own, since two revisions of the package `hunt` cannot be loaded in one."""
    sys.path.insert(0, directory)
    from hunt import gate, verified
    rows = []
    for p in gate.programs() + verified.programs():
        if p.edition in scope or (not scope and p.edition not in STABLE):
            files = {name: base64.b64encode(t if isinstance(t, bytes) else t.encode("utf-8")).decode("ascii")
                     for name, t in p.files.items()}
            rows.append({"name": p.name, "edition": p.edition, "digest": p.digest(), "files": files,
                         "floors": {pin: str(version) for pin, version in p.floors.items()},
                         "command": p.command, "mirrors": dict(p.mirrors)})
    return rows


def generate(directory, scope):
    """The rows of `emit`, checked."""
    try:
        proc = subprocess.run([sys.executable, "-I", "-B", os.path.abspath(__file__), "--emit", directory,
                               *sorted(scope)], capture_output=True, timeout=TIMEOUT, stdin=subprocess.DEVNULL,
                              cwd=directory, env={"PATH": os.defpath, "LC_ALL": "C", "TMPDIR": directory})
    except subprocess.TimeoutExpired:
        raise SliceError(f"its generators did not end in {TIMEOUT} s") from None
    if proc.returncode != 0:
        last = (proc.stderr.decode("utf-8", "replace").strip().splitlines() or ["no message"])[-1]
        raise SliceError(f"its generators failed: {last[:300]}")
    shape = {"name": str, "edition": str, "digest": str, "files": dict, "floors": dict, "command": str, "mirrors": dict}
    try:
        rows = json.loads(proc.stdout)
    except ValueError:
        rows = None
    if not isinstance(rows, list) or not all(
            isinstance(r, dict) and set(r) == set(shape) and all(isinstance(r[k], t) for k, t in shape.items())
            for r in rows):
        raise SliceError("its generators did not print the programs as JSON")
    if len({r["name"] for r in rows}) != len(rows):
        raise SliceError("two of its programs have one name")
    for row in rows:
        for name in row["files"]:
            if name.startswith("/") or ".." in name.split("/"):
                raise SliceError(f"{row['name']} has a file outside its package: {name}")
        if row["command"] not in ("check", "lock-check"):
            raise SliceError(f"{row['name']} is judged by {row['command']!r}, a command this gate does not run")
    return rows


def key(row):
    """What makes two programs one: their files, edition, floors, command and mirrors."""
    return (row["edition"], tuple(sorted(row["files"].items())), tuple(sorted(row["floors"].items())),
            row["command"], tuple(sorted(row["mirrors"].items())))


def measure(rows):
    """What `PINNED` pins, of `rows`: by edition, the programs, the distinct ones and the digest."""
    out = {}
    for edition in sorted({r["edition"] for r in rows}):
        of = [r for r in rows if r["edition"] == edition]
        lines = "".join(sorted(f"{r['name']} {r['digest']} "
                               f"{json.dumps([r['floors'], r['command'], r['mirrors']], sort_keys=True)}\n" for r in of))
        out[edition] = {"programs": len(of), "distinct": len({key(r) for r in of}),
                        "sha256": hashlib.sha256(lines.encode("utf-8")).hexdigest()}
    return out


def pin_of(tree):
    """The pin of the slice of a previous release: of `RELEASES`, or the `PINNED` of its tag."""
    if tree.commit in RELEASES:
        return RELEASES[tree.commit]
    data = tree.read(FILE)
    for node in ast.parse(data.decode("utf-8")).body if data is not None else ():
        if isinstance(node, ast.Assign) and [getattr(t, "id", None) for t in node.targets] == ["PINNED"]:
            return ast.literal_eval(node.value)
    raise SliceError(f"{FILE} there has no `PINNED`, and `RELEASES` does not name {tree.commit}")


def check_pin(rows, pin, scope, where):
    """Stops at a slice that is not the pinned one in every edition of `scope`. An edition with no
    program and no pin has none to miss; an empty pin pins nothing, so it is refused."""
    found = measure(rows)
    wanted = {e: p for e, p in pin.items() if e in scope}
    if found != wanted or not wanted:
        raise SliceError(f"it is {found}, and {where} pins {wanted}")


def at_revision(repo, commit, scope):
    """The slice of the generators at `commit`, extracted from git."""
    proc = subprocess.run(["git", "-C", repo, "archive", "--format=tar", commit, GENERATORS], capture_output=True)
    if proc.returncode != 0:
        raise SliceError(f"{commit} has no {GENERATORS}")
    with tempfile.TemporaryDirectory(prefix="preview-hunt-") as work:
        with tarfile.open(fileobj=io.BytesIO(proc.stdout)) as tar:
            tar.extractall(work, filter="data")
        return generate(os.path.join(work, GENERATORS), scope)


def runs(files):
    """Whether the program's manifest names an entry, so that `una run` has something to run, and
    why its run is not made, or None (`manifest.runs`: what it cannot read is never "no entry")."""
    try:
        what = manifest.runs(files.get("ita.una"), files.get("una.toml"))
    except manifest.Unread as error:
        return False, f"the gate cannot read what its manifest runs ({error}): its run is missing"
    if what in ("serve", "drive"):
        return False, f"its manifest has a `{what}` to run, which the slice does not run: its run is missing"
    return what == "entry", None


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
            check_pin(rows, *((pinned, scope, FILE) if which == "candidate" else (pin_of(tree), scope, "its release")))
        except SliceError as error:
            return [], {}, (f"{PART}: at the {which}, {error}",)
        slices.append(rows)
    out, contents = [], {}
    total = union(*slices)
    distinct = {key(row) for rows in slices for row in rows or ()}
    if {key(row) for _, row, _ in total} != distinct or len(total) != len(distinct):
        return [], {}, (f"{PART}: the union has {len(total)} programs, and the slices {len(distinct)} distinct ones",)
    for revision, row, _ in total:
        files, plain = [], {}
        for name, text in sorted(row["files"].items()):
            data = base64.b64decode(text)
            blob = "hunt:" + hashlib.sha256(data).hexdigest()
            contents[blob], plain[name] = data, data
            files.append((name, blob))
        entry, why = runs(plain)
        commands = ("check", "obligations", "report", "core") + (("run",) if entry else ()) \
            + (("lock-check",) if row["command"] == "lock-check" else ())
        out.append(make("hunt-slice", "hunt/" + row["name"], row["edition"], revision, tuple(files), commands,
                        (), (), tuple(sorted(row["floors"].items())), tuple(sorted(row["mirrors"].items())), why))

    def told(rows):
        return ", ".join(f"{e}: {m['programs']} programs, {m['distinct']} distinct, sha256 {m['sha256']}"
                         for e, m in measure(rows).items())
    log.append(f"the hunt's fixed slice, as pinned: at the candidate, {told(slices[1])}; " + (
        "the previous release has the same generators" if slices[0] is None else f"at the previous release, {told(slices[0])}"))
    names_no_entry = sum("run" not in p.commands and p.unrun is None for p in out)
    log.append(f"the hunt's fixed slice: {len(out)} programs compared, {sum('run' in p.commands for p in out)} of them "
               f"run, {names_no_entry} not run because they name no entry, "
               f"{sum('lock-check' in p.commands for p in out)} also with `una ita lock --check`")
    log += [f"the hunt's fixed slice: not run with `una run`: {p.path} ({p.revision}): {p.unrun}" for p in out if p.unrun]
    return out, contents, ()


def self_test(results, differential):
    """The tests of this module, appended to the gate's own self-test: (name, ok, detail).
    `differential` is the module `differential.py`, which runs the programs."""
    make = differential.Program
    here = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
    scope = {"0.3", "0.4", "0.5"}

    def add(name, ok, detail=""):
        results.append(("hunt slice: " + name, bool(ok), [str(detail)]))

    rows = generate(os.path.join(here, GENERATORS), scope)
    add("the generators of this checkout make the pinned slice", measure(rows) == PINNED, measure(rows))
    counts = collections.Counter(r["edition"] for r in rows)
    add("it has programs of every edition compared", set(counts) == scope, dict(counts))
    add("`--print` and the gate measure the same programs", generate(os.path.join(here, GENERATORS), set()) == rows)
    add("it has a program with root-version floors", any(r["floors"] for r in rows))
    changed = [dict(rows[0], digest="0" * 64)] + rows[1:]
    add("a program with other files is not the pinned slice", measure(changed) != PINNED)
    floored = [dict(r, floors={pin: "99" for pin in r["floors"]}) for r in rows]
    add("a program with another floor is not the pinned slice", measure(floored) != PINNED)
    add("a program less is not the pinned slice", measure(rows[1:]) != PINNED)

    def row(name, text, edition="0.4", floors=None):
        return {"name": name, "edition": edition, "digest": hashlib.sha256(text.encode()).hexdigest(),
                "files": {"ita.una": base64.b64encode(text.encode()).decode()}, "floors": floors or {},
                "command": "check", "mirrors": {}}
    a, twin, b, c = row("a", "x"), row("a2", "x"), row("b", "y"), row("c", "z")
    found = [(rev, r["name"], n) for rev, r, n in union([a, b], [a, twin, c])]
    add("the union keeps a program that only the previous release generates, and joins equal ones",
        found == [("both", "a", 2), ("base", "b", 1), ("candidate", "c", 1)], found)
    add("programs that differ in edition or floors stay apart",
        len(union(None, [a, row("d", "x", "0.5"), row("e", "x", floors={"p": "1"}), dict(a, name="f", command="lock-check"),
                         dict(a, name="g", mirrors={"s": "r"})])) == 5)
    for change in ({"command": "lock-check"}, {"mirrors": {"s": "r"}}):
        add(f"a program with another {list(change)[0]} is not the pinned slice",
            measure([dict(rows[0], **change)] + rows[1:]) != PINNED)

    def refuses(rows, pin, over=("0.4",)):
        try:
            check_pin(rows, pin, set(over), "x")
        except SliceError:
            return True
        return False
    pin = measure([a, b])
    add("the pinned slice passes", not refuses([a, b], pin))
    add("a pin of an edition that is not compared is not asked for", not refuses([a, b], dict(pin, **{"0.5": {}})))
    add("a slice with programs of an edition that has no pin is refused", refuses([a, row("d", "x", "0.6")], measure([a]), ("0.4", "0.6")))
    add("a pinned edition with no program is refused", refuses([a], measure([a, row("d", "x", "0.5")]), ("0.4", "0.5")))
    add("an empty slice with an empty pin is refused", refuses([], {}))

    with tempfile.TemporaryDirectory(prefix="hunt-slice-") as repo:
        env = dict(os.environ, GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1", GIT_AUTHOR_NAME="t",
                   GIT_AUTHOR_EMAIL="t@example.invalid", GIT_COMMITTER_NAME="t",
                   GIT_COMMITTER_EMAIL="t@example.invalid")

        def git(*args):
            return subprocess.run(["git", "-C", repo, *args], check=True, env=env, capture_output=True).stdout.decode()

        def commit(texts, broken=False, gate=None, pinned=None):
            hunt = os.path.join(repo, GENERATORS, "hunt")
            os.makedirs(hunt, exist_ok=True)
            program = ("import hashlib\nclass P:\n    def __init__(self, n, t):\n"
                       "        self.name, self.edition, self.files, self.floors = n, '0.4', {'ita.una': t}, {}\n"
                       "        self.command, self.mirrors = 'check', {}\n"
                       "    def digest(self):\n        return hashlib.sha256(self.files['ita.una'].encode()).hexdigest()\n")
            for name, body in (("__init__", ""), ("p", program), ("verified", "def programs():\n    return []\n"),
                               ("gate", gate if gate is not None else "raise ValueError('no form')\n" if broken else "from .p import P\ndef programs():\n"
                                f"    return [P(n, t) for n, t in {sorted(texts.items())!r}]\n")):
                with open(os.path.join(hunt, name + ".py"), "w", encoding="utf-8") as f:
                    f.write(body)
            os.makedirs(os.path.join(repo, os.path.dirname(FILE)), exist_ok=True)
            with open(os.path.join(repo, FILE), "w", encoding="utf-8") as f:
                f.write("" if pinned is None else f"PINNED = {pinned!r}\n")
            git("add", "-A")
            git("commit", "-q", "--allow-empty", "-m", "c")
            return tree()

        def tree():
            head = git("rev-parse", "HEAD").strip()
            listing = git("ls-tree", "-r", "HEAD").splitlines()
            shown = {FILE: git("show", f"HEAD:{FILE}").encode()} if any(line.endswith(FILE) for line in listing) else {}
            return collections.namedtuple("T", "repo commit blobs read")(
                repo, head, {line.split("\t")[1]: line.split()[2] for line in listing}, shown.get)
        git("init", "-q", "-b", "main")
        git("commit", "-q", "--allow-empty", "-m", "empty")
        empty = tree()
        texts = {"a": "ita a", "b": "ita b"}
        first = commit(texts)
        old = commit(texts, pinned=measure(at_revision(repo, first.commit, {"0.4"})))
        new = commit({"a": "ita a", "c": "ita c\nrun  -- it\n  entry m\n"})
        broken = commit({}, broken=True)
        pins = measure(at_revision(repo, new.commit, {"0.4"}))
        log = []
        out, contents, lacks = programs(old, new, {"0.4"}, log, make, pins)
        add("each revision's own generators run, and the union is compared",
            not lacks and [(p.path, p.revision) for p in out]
            == [("hunt/a", "both"), ("hunt/b", "base"), ("hunt/c", "candidate")], (out, lacks))
        add("only a program with an entry runs", [("run" in p.commands) for p in out] == [False, False, True], out)
        add("every file of a program has its contents", all(blob in contents for p in out for _, blob in p.files))
        add("the log says how many programs have no entry and are not run",
            any("3 programs compared, 1 of them run, 2 not run because they name no entry" in line for line in log), log)
        row_of = "from .p import P\ndef programs():\n    p = P('a', 'ita a')\n"
        shapes = [commit({}, gate=text) for text in (
            "print('hello')\nfrom .p import P\ndef programs():\n    return [P('a', 'ita a')]\n",
            "import os\nos._exit(0)\n",
            "from .p import P\ndef programs():\n    return [P('a', 'ita a'), P('a', 'ita b')]\n",
            row_of + "    p.files['../x'] = 'y'\n    return [p]\n", row_of + "    p.files['/x'] = 'y'\n    return [p]\n",
            row_of + "    p.command = 'run'\n    return [p]\n", "import time\ntime.sleep(60)\n")]
        loud, silent, twins, outside, absolute, other, slow = shapes
        nothing = commit({}, pinned=measure([]))
        partial = commit({"a": "ita a"}, pinned=measure(at_revision(repo, first.commit, {"0.4"})))
        for name, args, want in (
                ("a generator that prints gives no slice", (old, loud, pins), "as JSON"),
                ("a generator that ends with no output gives no slice", (old, silent, pins), "as JSON"),
                ("two programs of one name give no slice", (old, twins, pins), "one name"),
                ("a file above its package gives no slice", (old, outside, pins), "outside its package"),
                ("a file with an absolute path gives no slice", (old, absolute, pins), "outside its package"),
                ("a command that the gate does not run gives no slice", (old, other, pins), "does not run"),
                ("a previous release whose slice is empty has no slice", (nothing, new, pins), "pins {}"),
                ("a previous release whose slice is not its tag's pin has no slice", (partial, new, pins), "at the previous"),
                ("a previous release with no pin has no slice", (first, new, pins), "has no `PINNED`"),
                ("a slice that is not the pinned one is missing from the corpus", (old, new, PINNED), "pins"),
                ("a candidate with no generators has no slice", (old, empty, pins), "has no"),
                ("a previous release with no generators has no slice", (empty, new, pins), "has no"),
                ("generators that fail give no slice", (old, broken, pins), "no form")):
            out, _, lacks = programs(args[0], args[1], {"0.4"}, [], make, args[2])
            add(name, not out and lacks and lacks[0].startswith(PART) and want in lacks[0], lacks)
        same = programs(new, new, {"0.4"}, log, make, pins)[0]
        add("the same generators at both revisions run once", {p.revision for p in same} == {"both"}, same)
        limit = globals()["TIMEOUT"]
        try:
            globals()["TIMEOUT"] = 1
            _, _, lacks = programs(old, slow, {"0.4"}, [], make, pins)
        finally:
            globals()["TIMEOUT"] = limit
        add("generators that do not end give no slice", lacks and "did not end" in lacks[0], lacks)
        os.environ["PREVIEW_GATE_PROBE"] = "1"
        try:
            seen = commit({}, gate="import os\nfrom .p import P\ndef programs():\n    here = os.path.realpath('.')\n"
                                   "    open('mark', 'w').close()\n"
                                   "    return [P('a', 'probe' in os.environ or here), P('b', repr(sorted(os.environ)))]\n")
            found = {r["name"]: base64.b64decode(r["files"]["ita.una"]).decode() for r in at_revision(repo, seen.commit, {"0.4"})}
        finally:
            del os.environ["PREVIEW_GATE_PROBE"]
        add("the generators run in their temporary directory, with none of the gate's variables",
            os.path.basename(found["a"]) == os.path.basename(GENERATORS) and "PROBE" not in found["b"] and "HOME" not in found["b"]
            and not os.path.exists("mark"), found)
        for name, text, want in (("a server", "ita a\nserve\n  module m\n", "serve"), ("a driver", "ita a\ndrive\n  module m\n", "drive"),
                                 ("a manifest that the gate cannot read", "ita a\nrun x\n", "cannot read")):
            at = commit({"a": text})
            found = programs(at, at, {"0.4"}, [], make, measure(at_revision(repo, at.commit, {"0.4"})))[0]
            add(f"{name} in the slice is a missing run", len(found) == 1 and want in (found[0].unrun or ""), found)

    # Every program of the real slice is compared, with the commands, floors and mirrors it needs.
    with tempfile.TemporaryDirectory(prefix="hunt-slice-") as work:
        real = collections.namedtuple("T", "repo commit blobs read")(here, "HEAD", {GENERATORS + "/x": "0"}, lambda _: None)
        saved = globals()["at_revision"]
        try:
            globals()["at_revision"] = lambda *_: rows
            out, contents, lacks = programs(real, real, scope, [], make)
        finally:
            globals()["at_revision"] = saved
        add("every distinct program of the pinned slice is compared, once", not lacks and len(out) == len({p.path for p in out})
            == sum(p["distinct"] for p in PINNED.values()), (len(out), lacks))
        add("each runs `check`, `obligations`, `report` and `core`, and has an Itaoca of its own",
            out and all(p.commands[:4] == ("check", "obligations", "report", "core") and p.floors is not None for p in out))
        locked = [p for p in out if "lock-check" in p.commands]
        add("the programs that the hunt judges by `una ita lock --check` run it, with their mirrors",
            len(locked) == len({key(r) for r in rows if r["command"] == "lock-check"}) > 0 and any(p.mirrors for p in locked),
            len(locked))
        # A stand-in `una` that prints its arguments, its Itaoca and what that holds.
        una = os.path.join(work, "una")
        with open(una, "w", encoding="utf-8") as f:
            f.write(f"#!{sys.executable}\nimport json, os, sys\nhome = os.environ.get('UNA_ITAOCA', '')\n"
                    "text = {os.path.relpath(os.path.join(at, n), home): open(os.path.join(at, n)).read()\n"
                    "        for at, _, names in os.walk(home) for n in names} if home else None\n"
                    "kind = 'diagnostics' if sys.argv[2] == 'check' else sys.argv[2]\n"
                    "print(json.dumps({'schema': 'una.' + kind + '/1', 'diagnostics': [],\n"
                    "                  'obligations': [], 'args': sys.argv[1:], 'home': text}))\n")
        os.chmod(una, 0o755)
        saved = os.environ.get("UNA_ITAOCA")
        os.environ["UNA_ITAOCA"] = work
        try:
            samples = [("its floors", [p for p in out if p.floors][:1]), ("its mirrors", [p for p in locked if p.mirrors][:1])]
            add("the slice compared has a program with floors and one with mirrors", all(some for _, some in samples), samples)
            for what, p in ((what, p) for what, some in samples for p in some):
                found, why = differential.outputs(una, p, work, contents)
                homes = {c: d["home"] for c, (_, d) in (found or {}).items()}
                floors = {os.path.join("registry", hashlib.sha256(pin.encode()).hexdigest(), "root-version"): f"{v}\n"
                          for pin, v in p.floors or ()}
                add(f"every command of a program gets an Itaoca that holds {what}, not the machine's",
                    set(homes) == set(p.commands) and all(
                        {n: t for n, t in (h or {}).items() if n != "mirrors.una"} == floors
                        and ("mirrors.una" in (h or {})) == (c == "lock-check" and bool(p.mirrors)) for c, h in homes.items()),
                    (homes, why))
                if p.mirrors:
                    args = (found or {}).get("lock-check", (None, {}))[1].get("args")
                    named = (homes.get("lock-check") or {}).get("mirrors.una", "")
                    add("`lock-check` is `una --json ita lock --check .`, and its mirrors name the program's registries",
                        args == ["--json", "ita", "lock", "--check", "."]
                        and all(f'  {s}\n    "file://$CASE/{rel}"\n' in named for s, rel in p.mirrors), (args, homes, why))
        finally:
            os.environ.pop("UNA_ITAOCA", None)
            if saved is not None:
                os.environ["UNA_ITAOCA"] = saved


if __name__ == "__main__":
    if sys.argv[1:2] == ["--emit"]:
        json.dump(emit(sys.argv[2], set(sys.argv[3:])), sys.stdout)
    elif sys.argv[1:] == ["--print"]:
        root = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
        print(json.dumps(measure(generate(os.path.join(root, GENERATORS), set())), indent=4))
    else:
        sys.exit("usage: hunt_slice.py --print")
