"""The runs of the three example servers in the preview gate (ADR 0144 G6 items 2 and 3, #3389;
docs/release-gates.md §2, "The preview gate").

`examples/health`, `examples/orders` and `examples/proxy` grant `serve`. Each runs from its
committed script of connections, `una --json run . --virtual-time --serve-script <script>
--serve-out <file>`, which opens no listener. Only a test build of `una` runs a script
(`spec/31 §8` rule 6), so these runs, and no other package or command, use release builds with the
one feature `test-hooks` of `una-cli`, of the previous release's tag and of the candidate. The gate
compares the document of the run, as for every program, and the file of `--serve-out`: what each
connection receives.

The scripts, servers/<name>.jsonl (each connection sends one request, whole):
  health  GET /health (200); GET /other and POST /health (404): both of its replies
  orders  GET /nothing (404); GET /orders/seven (400); DELETE /orders/7 (405); POST /orders/7 with
          `{}` and with a quantity of 0 (400 each): the replies made without the store
  proxy   POST /a and DELETE /a (405): the reply made without the upstream
No script causes a request to another server. The trace does not show one (`spec/26 §6` rule 4), so
a reviewer of a script judges that. The runs cover `orders` and `proxy` in part.

`SERVERS` is a closed list. Another package that grants `serve`, a missing script, a missing test
build, or a run that gives no document or no `--serve-out` makes the gate INCOMPLETE.

The environment of a run is made here, so no variable of the caller reaches it: a program in the
solver's place and every other hook stay off.

Cost: one run per server, binary and version of its files.
"""

import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile

SERVERS = ("examples/health", "examples/orders", "examples/proxy")
SUMMARY = "3 examples run from scripts in test builds: health; orders and proxy in part"
SCRIPTS = "scripts/preview-gate/servers"
KEPT = SCRIPTS + "/kept-builds.txt"
KEPT_LINE = re.compile(r"(v[0-9.]+) (\S+) ([0-9a-f]{64})")
TIMEOUT = 300


def environment(home):
    """The whole environment of a run."""
    return {"PATH": "/usr/bin:/bin", "LC_ALL": "C", "NO_COLOR": "1", "UNA_ITAOCA": home, "UNA_TEST_RUN_SERVER": "1"}


def digest(path):
    with open(path, "rb") as f:
        return hashlib.sha256(f.read()).hexdigest()


def kept(text, path, tag, target):
    """Whether `text`, the file of kept builds, records the file at `path` for the tag and target."""
    listed = [m.groups() for line in text.splitlines() for m in [KEPT_LINE.fullmatch(line.strip())] if m]
    return os.path.isfile(path) and (tag, target, digest(path)) in listed


def run_once(gate, una, files, script):
    """One run: ((exit code, document), the bytes received by each connection), or why there is
    none. None for a time-out or a wall-clock `unknown`."""
    work = tempfile.mkdtemp(prefix="serve-")
    try:
        directory, home, out = (os.path.join(work, n) for n in ("p", "itaoca", "received"))
        os.mkdir(home)
        for name, data in files.items():
            path = os.path.join(directory, name)
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "wb") as f:
                f.write(data)
        with open(os.path.join(work, "script"), "wb") as f:
            f.write(script)
        try:
            proc = subprocess.run([una, "--json", "run", ".", "--virtual-time", "--serve-script",
                                   os.path.join(work, "script"), "--serve-out", out], cwd=directory,
                                  env=environment(home), capture_output=True, stdin=subprocess.DEVNULL, timeout=TIMEOUT)
        except subprocess.TimeoutExpired:
            return None
        text = proc.stdout.decode("utf-8", "replace")
        for root in sorted({directory, os.path.realpath(directory)}, key=len, reverse=True):
            text = text.replace(root, gate.CASE_TOKEN)
        doc, problem = gate.document("run", proc.returncode, text, proc.stderr.decode("utf-8", "replace"))
        if problem:
            return f"`una run` of its script gave no una document: {problem}"
        if gate.wallclock(doc, "run"):
            return None
        if doc.get("schema", "").split("/")[0] != "una.run" or not os.path.isfile(out):
            return "its script did not run: no --serve-out"
        with open(out, encoding="utf-8") as f:
            received = [json.loads(line) for line in f if line.strip()]
        return (proc.returncode, doc), received
    finally:
        shutil.rmtree(work, ignore_errors=True)


def run(gate, una, files, script):
    """`run_once`, once more after a time-out or a wall-clock `unknown` (G6 item 5)."""
    found = run_once(gate, una, files, script)
    if found is None:
        found = run_once(gate, una, files, script)
    return "a wall-clock unknown or a time-out persisted after one re-run" if found is None else found


def compare(gate, base, cand, manifest_edition, tests, volatile, log):
    """Runs the three servers. `gate` is differential.py; `tests` the two test builds, the
    previous release's and the candidate's, or None. Returns (differences, incomplete, runs) as
    `run_differential` does."""
    differences, incomplete, ran = [], [], 0
    rules, _ = gate.read_volatile(volatile)
    if tests is not None:
        for which, tree, una in (("previous release", base, tests[0]), ("candidate", cand, tests[1])):
            log.append(f"servers: the test build of the {which} ({tree.commit}): sha256 {digest(una)}")
    old, new = (gate.packages(t, "examples", 1, manifest_edition) for t in (base, cand))
    for path in SERVERS:
        versions = [(rev, tree, table[path]) for rev, tree, table in (("base", base, old), ("candidate", cand, new))
                    if path in table]
        if len(versions) == 2 and versions[0][2] == versions[1][2]:
            versions = [("both", cand, new[path])]
        name = path.split("/")[1]
        script = cand.read(f"{SCRIPTS}/{name}.jsonl")
        if script is not None:
            log.append(f"servers: the script of {path}: sha256 {hashlib.sha256(script).hexdigest()}")
        if not versions:
            absent = gate.Program("examples", path, "-", "both", (), ("run",), ())
            incomplete.append((absent, "no such package: the list of servers in servers.py is out of date"))
        for revision, tree, (edition, listing, *_) in versions:
            program = gate.Program("examples", path, edition, revision, listing, ("run",), ())
            if script is None or tests is None:
                incomplete.append((program, "it grants `serve`, and its run is missing (#3389): "
                                   + (f"no {SCRIPTS}/{name}.jsonl" if script is None else "no test builds")))
                continue
            content = tree.read_many([f"{path}/{n}" for n, _ in listing])
            files = {n: content[f"{path}/{n}"] for n, _ in listing}
            found = [run(gate, una, files, script) for una in tests]
            problems = [f"{side}: {f}" for side, f in zip(("previous", "candidate"), found) if isinstance(f, str)]
            if problems:
                incomplete.append((program, "; ".join(problems)))
                continue
            ran += 1
            a, b = (dict(gate.normalize("run", result, rules), received=received) for result, received in found)
            if json.dumps(a) != json.dumps(b):
                differences.append((program, {
                    "command": "run", "at": gate.first_difference(a, b) or "/", "base": {"run": a},
                    "candidate": {"run": b}, "errors": {"base": [], "candidate": []},
                    "places": {"base": [], "candidate": []}}))
            else:
                log.append(f"servers: {path} ({revision}): the run of its script and the bytes that its "
                           f"{len({r.get('connection') for r in a['received']})} connections receive are the same")
    return differences, incomplete, ran


def self_test(results, gate, root):
    """The conformance of these runs, on stand-in builds: (name, ok, detail) in `results`."""
    def add(name, ok, detail=""):
        results.append(("servers: " + name, bool(ok), [str(detail)]))
    with open(os.path.join(root, "docs/release-gates.md"), encoding="utf-8") as f:
        text = f.read()
    listed = ", ".join(f"`{s}`" for s in SERVERS[:-1]) + f" and `{SERVERS[-1]}` grant `serve`"
    add("docs/release-gates.md names the same three packages", listed in text, listed)
    add("docs/release-gates.md states the PASS line", f'"{SUMMARY}"' in text)
    here = os.path.join(root, SCRIPTS)
    scripts = {s: os.path.join(here, s.split("/")[1] + ".jsonl") for s in SERVERS}
    add("each server has its script, and no other script is there",
        {os.path.basename(p) for p in scripts.values()} == {n for n in os.listdir(here) if n.endswith(".jsonl")})

    class Tree:
        """A revision held in memory."""
        def __init__(self, files):
            self.files, self.commit = files, "0" * 40
            self.blobs = {p: hashlib.sha256(d).hexdigest() for p, d in files.items()}

        def read(self, path):
            return self.files.get(path)

        def read_many(self, paths):
            return {p: self.files.get(p) for p in paths}

    def tree(drop=None, edit=None):
        files = {f"{s}/{n}": d for s in SERVERS for n, d in (
            ("ita.una", b"ita x\n  edition 0.4\n\nrun\n  entry m\n  grants\n    serve \"http://127.0.0.1:1\"\n"),
            ("src/m.una", ("module " + s.split("/")[1]).encode()))}
        for s in SERVERS:
            with open(scripts[s], "rb") as f:
                files[f"{SCRIPTS}/{s.split('/')[1]}.jsonl"] = f.read()
        files.update(edit or {})
        return Tree({p: d for p, d in files.items() if p != drop})
    with tempfile.TemporaryDirectory(prefix="servers-") as work:
        def build(name, trace="[]", received='{"connection": 1, "bytes": "b2s="}', extra=""):
            path = os.path.join(work, name)
            with open(path, "w", encoding="utf-8") as f:
                f.write(f"#!{sys.executable}\nimport json, os, sys\n{extra}\n"
                        "if any(k.startswith('UNA_') and k not in ('UNA_ITAOCA', 'UNA_TEST_RUN_SERVER') for k in os.environ) "
                        "or os.environ.get('UNA_TEST_RUN_SERVER') != '1' or os.listdir(os.environ['UNA_ITAOCA']):\n"
                        "    sys.exit(3)\n"
                        f"open(sys.argv[sys.argv.index('--serve-out') + 1], 'w').write({received!r})\n"
                        "proxy = 'module proxy' in open('src/m.una').read()\n"
                        f"print(json.dumps({{'schema': 'una.run/1', 'status': 'ok', 'output': [], 'trace': {trace} if proxy else []}}))\n")
            os.chmod(path, 0o755)
            return path
        same, twin = build("same"), build("twin")

        def check(name, base, cand, tests, want):
            log = []
            differ, missing, ran = compare(gate, base, cand, lambda *_: "0.4", tests, gate.VOLATILE, log)
            got = ([p.path for p, _ in differ], [p.path for p, _ in missing], ran)
            add(name, got == want, (got, [d for _, d in missing]))
        every = list(SERVERS)
        check("three equal runs pass", tree(), tree(), (same, twin), ([], [], 3))
        check("another trace of one server is a difference", tree(), tree(), (same, build("trace", "[1]")),
              (["examples/proxy"], [], 3))
        check("other received bytes are a difference", tree(), tree(),
              (same, build("bytes", received='{"connection": 1, "bytes": "bm8="}')), (every, [], 3))
        check("a missing script is INCOMPLETE", tree(), tree(f"{SCRIPTS}/orders.jsonl"), (same, twin),
              ([], ["examples/orders"], 2))
        check("no test builds are INCOMPLETE", tree(), tree(), None, ([], every, 0))
        check("a build that runs no script is INCOMPLETE", tree(), tree(),
              (build("none", extra="print(json.dumps({'schema': 'una.diagnostics/1', 'diagnostics': [{'code': 'x'}]})); "
                                   "sys.exit(2)"), twin), ([], every, 0))
        check("a server whose files changed runs in both versions", tree(edit={"examples/health/src/m.una": b"module h\n"}),
              tree(), (same, twin), ([], [], 4))
        saved = dict(os.environ)
        try:
            os.environ.update(UNA_SOLVER_STAND_IN="/bin/true", UNA_TEST_OTHER="1")
            check("a stand-in solver and other hooks of the caller do not reach a run", tree(), tree(), (same, twin),
                  ([], [], 3))
        finally:
            os.environ.clear()
            os.environ.update(saved)
        record = f"# a comment\nv0.5.7 t {digest(same)}\n"
        add("a kept build with the recorded SHA-256 is used", kept(record, same, "v0.5.7", "t"))
        add("a kept build with another SHA-256 is not", not kept(record, build("other", "[2]"), "v0.5.7", "t"))
        add("a kept build of another tag or target is not",
            not kept(record, same, "v0.5.6", "t") and not kept(record, same, "v0.5.7", "u"))
        fourth = ("ita x\n  edition 0.4\n\nrun\n  entry m\n  grants\n    serve \"http://127.0.0.1:1\"\n").encode()
        excluded = []
        found = gate.corpus(tree(), tree(edit={"examples/fourth/ita.una": fourth, "examples/fourth/src/m.una": b"module m\n"}),
                            {"0.4"}, lambda _: {}, lambda *_: "0.4", excluded)
        add("a fourth server in examples/ is left to INCOMPLETE, and the three are not",
            [p.path for p in found if p.unrun] == ["examples/fourth"], found)


if __name__ == "__main__":
    if len(sys.argv) == 5 and sys.argv[1] == "--kept":
        with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "servers/kept-builds.txt"), encoding="utf-8") as f:
            sys.exit(0 if kept(f.read(), *sys.argv[2:]) else 1)
    sys.exit("usage: servers.py --kept FILE TAG TARGET")
