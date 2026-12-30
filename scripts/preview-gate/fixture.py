"""A small repository and two stand-in binaries for the self-tests of the preview gate's kinds
(addition.py, moved_error.py, internal_error.py), stable.py, servers.py and scope. scripts/preview-gate.py --self-test
runs them; nothing here is read by a run of the gate."""

import hashlib
import json
import os
import shlex
import shutil
import subprocess
import sys
import tempfile

import parts

STAND_IN = r'''#!{python}
import json, os, re, sys
ROLE, HERE = {role!r}, {here!r}
documents = json.load(open(os.path.join(HERE, "documents.json"), encoding="utf-8"))
if sys.argv[1] == "--version":
    print("una 0.0.0\n" + documents.get("--version", "editions: 0.1, 0.2, 0.3, 0.4, 0.5"))
    sys.exit(0)
text = ""
for at, _, names in sorted(os.walk(".")):
    for name in sorted(names):
        if name.endswith(".una"):
            text += open(os.path.join(at, name), encoding="utf-8").read()
key = (re.findall(r"^-- key2: (\w+)", text, re.M) or re.findall(r"^-- key: (\w+)", text, re.M) or [""])[0]
command = sys.argv[2]
if "--serve-out" in sys.argv:
    at = {{flag: sys.argv[sys.argv.index(flag) + 1] for flag in ("--serve-script", "--serve-out")}}
    opened = {{json.loads(line)["connection"] for line in open(at["--serve-script"], encoding="utf-8")}}
    with open(at["--serve-out"], "w", encoding="utf-8") as f:
        f.writelines(json.dumps({{"connection": c, "bytes": "b2s="}}) + "\n" for c in sorted(opened))
default = {{"check": {{"schema": "una.diagnostics/1", "diagnostics": []}},
           "obligations": {{"schema": "una.obligations/1", "obligations": []}},
           "report": {{"schema": "una.report/3", "native": {{"linker": ROLE}}}},
           "core": {{"schema": "una.core/1", "modules": []}},
           "run": {{"schema": "una.run/1", "status": "ok", "output": [], "trace": []}},
           "test": {{"schema": "una.test/2", "tests": []}}}}
out = documents.get(key, {{}}).get(command, {{}}).get(ROLE, default[command])
locked = documents.get("--steps")
if locked and os.path.exists("ita.lock") and f"  steps {{locked[ROLE]}}\n" not in open("ita.lock", encoding="utf-8").read():
    out = {{"exit": 1, "doc": {{"schema": "una.diagnostics/1", "diagnostics": [
        {{"code": "U5003", "severity": "error", "message": "m", "primary": {{"file": "ita.lock"}}}}]}}}}
encoding = documents.get("--encoding")
if encoding and os.path.exists("ita.lock") and f'encoding "{{encoding[ROLE]}}' not in open("ita.lock", encoding="utf-8").read():
    out = {{"exit": 1, "doc": {{"schema": "una.diagnostics/1", "diagnostics": [
        {{"code": {{"old": "U7009", "new": "U5003"}}[ROLE], "severity": "error", "message": "m",
          "primary": {{"file": "ita.lock", "start": {{"line": 4, "col": 12}}}}}}]}}}}
if "signal" in out:
    os.kill(os.getpid(), out["signal"])
if "raw" in out:
    sys.stdout.write(out["raw"])
    sys.exit(out["exit"])
doc = out.get("doc", out)
print(json.dumps(doc))
sys.exit(out["exit"] if "doc" in out else 0)
'''

# A front for a stand-in, in sh: starting Python for each call is most of the work of the self-test. It prints the
# answer that the stand-in has when nothing names the program, and hands every other call to the stand-in, as it came.
# It reads no key exactly: it answers only when no key of the program's sources is quoted in the behavior file, and
# hands over whatever it does not read plainly (a hidden entry, a symbolic link, a source that does not end in a
# line end, a byte outside ASCII but one `§` in a line without a key) and every call when the behavior file has a
# name that starts with `--`, which holds for every program. Only `--version` is not such a name: a stand-in reads
# it for `una --json --version` alone, a call that the front hands over. Text of a case is only compared, never run.
FRONT = r'''#!/bin/sh
stand_in={full} behavior={behavior} known= more=
{commands}
[ "$#" -ge 2 ] && [ "$1" = --json ] && [ "${{LC_ALL-}}" = C ] && [ -f "$behavior" ] && [ -r "$behavior" ] || exec "$stand_in" "$@"
for word in "$@"; do
  [ "$word" != --serve-out ] || exec "$stand_in" "$@"
done
{{ IFS= read -r known; IFS= read -r more; }} < "$behavior"
[ -z "$more" ] || exec "$stand_in" "$@"

# Whether no key of the source `$1` is known.
unknown() {{
  while IFS= read -r line; do
    case $line in *"-- key"*)
      case $line in *[!\ -~]*) return 1 ;; esac
      line=${{line#*"-- key"}}
      case $line in
        *"-- key"*) return 1 ;;
        ": "*) line=${{line#": "}} ;;
        "2: "*) line=${{line#"2: "}} ;;
        *) continue ;;
      esac
      line=${{line%%[!A-Za-z0-9_]*}}
      [ -n "$line" ] || return 1
      case $known in *"\"$line\""*) return 1 ;; esac ;;
    *[!\ -~]*)
      line=${{line%%§*}}${{line#*§}}
      case $line in *[!\ -~]*) return 1 ;; esac ;;
    esac
  done < "$1"
  [ -z "$line" ]
}}

# Whether that holds for every source below the directory `$1`.
plain() {{
  for entry in "$1"/* "$1"/.*; do
    case $entry in */. | */..) continue ;; esac
    [ ! -L "$entry" ] || return 1
    [ -e "$entry" ] || continue
    case $entry in */.*) return 1 ;; esac
    if [ -d "$entry" ]; then
      plain "$entry" || return 1
    else
      case $entry in *.una) [ -r "$entry" ] && unknown "$entry" || return 1 ;; esac
    fi
  done
}}
case $known in
  *'""'*) exec "$stand_in" "$@" ;;
  "{{"*"}}") ;;
  *) exec "$stand_in" "$@" ;;
esac
names=$known
while :; do
  case $names in *'"--'*) names=${{names#*'"--'}} ;; *) break ;; esac
  case $names in 'version": '*) ;; *) exec "$stand_in" "$@" ;; esac
done
plain . || exec "$stand_in" "$@"
printf '%s\n' "$answer"
'''


def front(path, full, role, behavior):
    """Writes the front of the stand-in `full` at `path`. `behavior` is the word of its behavior file in sh. The
    answers are those of the stand-in's own text."""
    with open(full, encoding="utf-8") as f:
        text = f.read()
    default = eval(text[text.index("default = ") + len("default = "):text.index("\nout = ")], {"ROLE": role})
    commands = "".join(f"  {command}) answer={shlex.quote(json.dumps(answer))} ;;\n" for command, answer in default.items())
    with open(path, "w", encoding="utf-8") as f:
        f.write(FRONT.format(commands=f"case ${{2-}} in\n{commands}  *) exec \"$stand_in\" \"$@\" ;;\nesac",
                             behavior=behavior, full=shlex.quote(full)))
    os.chmod(path, 0o755)
    return path


# The stand-ins that FRONT was written for: preview-gate.py's and STAND_IN. When one learns something new (a file, a
# variable, an argument, a name of the behavior file), the front may answer past it. So first look whether FRONT hands
# over every call that the change concerns, add such a call to `front_test`, and only then change the digest here.
WRITTEN_FOR = ("92e6ac6d99513f8f", "aab5476cd6ca5a5a")


def front_test(gate_stand_in):
    """The front against the stand-in it is for: the same answer for calls of each kind, and for the kinds that it must
    hand over, that it does. One row of the self-test."""
    found = tuple(hashlib.sha256(text.encode()).hexdigest()[:16] for text in (gate_stand_in, STAND_IN))
    wrong = [] if found == WRITTEN_FOR else [f"a stand-in changed, see WRITTEN_FOR: {found}"]
    plain, known = "-- spec: spec/29 §5\n-- key: other\nmodule m\n", "-- key: k\nmodule m\n"
    behavior = {"k": {"check": {role: {"raw": f"{role}\n", "exit": 3} for role in ("old", "new")}}}
    calls = [(f"`{command}`", plain, [command, "."], behavior, True) for command in ("check", "obligations", "report", "core", "run", "test")]
    version, steps = {"--version": "editions: 0.3"}, {"--steps": {"old": "5", "new": "6"}}
    calls += [("a grant", plain, ["run", ".", "--grant", "console"], behavior, True), ("no key", "module m\n", ["check", "."], behavior, True),
              ("no behavior", known, ["check", "."], {}, True), ("a known key", known, ["check", "."], behavior, False),
              ("a name for every program", plain, ["check", "."], dict(behavior, **{"--any": "x"}), False),
              ("the steps of a lock", plain, ["check", "."], {**behavior, **steps}, False),
              ("the encoding of a lock", plain, ["check", "."], {**behavior, "--encoding": {"old": "una-smt-1", "new": "una-smt-2"}}, False),
              ("the steps after the version", plain, ["check", "."], {**version, **behavior, **steps}, False),
              ("the steps before the version", plain, ["check", "."], {**steps, **behavior, **version}, False),
              ("a longer name than the version's", plain, ["check", "."], {**behavior, "--versions": "x"}, False),
              ("a known key and the version", known, ["check", "."], {**version, **behavior}, False),
              ("the version itself", plain, ["--version"], version, False),
              ("no final line end", plain + "-- key: k", ["check", "."], behavior, False),
              *((f"`{command}` and the version", plain, [command, "."], {**version, **behavior}, True)
                for command in ("check", "obligations", "report", "core", "run", "test")),
              ("another command", plain, ["--version"], behavior, False)]
    serve = ("--serve-out", plain, ["run", ".", "--serve-script", "../script", "--serve-out", "../out"], behavior, False)
    with tempfile.TemporaryDirectory(prefix="preview-gate-front-") as tmp:
        program, documents = os.path.join(tmp, "p"), os.path.join(tmp, "documents.json")
        os.makedirs(os.path.join(program, "src"))
        for name, text in (("p/ita.una", "ita p\n  version 0.1.0\n"), ("p/ita.lock", "lock\n"), ("script", '{"connection": 1}\n')):
            with open(os.path.join(tmp, name), "w", encoding="utf-8") as f:
                f.write(text)
        env = dict(os.environ, LC_ALL="C", FAKE_BEHAVIOR=documents, FAKE_STATE=tmp)
        for role in ("old", "new"):
            for kind, text, where, more in (("preview-gate.py", gate_stand_in % role, '"${FAKE_BEHAVIOR-}"', []),
                                            ("fixture.py", STAND_IN.format(python=sys.executable, role=role, here=tmp), shlex.quote(documents), [serve])):
                full = os.path.join(tmp, role)
                with open(full, "w", encoding="utf-8") as f:
                    f.write(text)
                os.chmod(full, 0o755)
                binaries = (full, front(os.path.join(tmp, f"front-{role}"), full, role, where))

                def ask(una, call):
                    _, source, args, behaviors, _ = call
                    for path, held in (("p/src/main.una", source), ("documents.json", json.dumps(behaviors))):
                        with open(os.path.join(tmp, path), "w", encoding="utf-8") as f:
                            f.write(held)
                    out = subprocess.run([una, "--json", *args], cwd=program, env=env, capture_output=True, stdin=subprocess.DEVNULL)
                    return out.returncode, out.stdout, out.stderr
                expected = [ask(full, call) for call in calls + more]
                wrong += [f"{kind}, {role}, {call[0]}: another answer" for call, want in zip(calls + more, expected) if ask(binaries[1], call) != want]
                with open(full, "w", encoding="utf-8") as f:  # what now says `handed` came past the front
                    f.write("#!/bin/sh\necho handed\n")
                wrong += [f"{kind}, {role}, {call[0]}: {'handed over' if call[4] else 'not handed over'}" for call, want in zip(calls + more, expected)
                          if ask(binaries[1], call) != (want if call[4] else (0, b"handed\n", b""))]
    return "the front of a stand-in answers as the stand-in does, and hands over what it must", not wrong, wrong


class Fixture:
    """The repository, whose tag v0.5.7 has the cases `types/h` and `types/k`, and with `served` the
    example servers and their scripts. The tag v0.5.6 names the same commit."""

    NUMERICS = "docs/spec/29-numerics.md"
    QUOTE = "Ranges with float bounds are syntax errors until a later step."
    TWICE = "This sentence is in the file twice."
    PERMITS = "A later release may also accept the constructs of `spec/29`."
    HEAD = "# Numerics\n\n"
    ARRAYS = "\n## 17. Arrays\n\n1. **Types.** Two words.\n"
    RULES = "## 5. Order\n\n1. **Order.** A rule.\n2. **Named.** (ADR 0114 rule 1.) A rule.\n"
    NUMERICS_AFTER = HEAD + RULES + "7. **Ranges.** (ADR 0114 rule 1.) A range.\n\n## 6. Next\n" + ARRAYS
    # Line 9 is inside `f`, line 12 inside `g`, with the four lines that `case` writes first.
    BODY = "module m\n\npub f() -> Int\n=\n  1\n\npub g() -> Int\n=\n  2\n"

    # The manifests of the tag's cases `types/m` and `types/t`: something of each kind that the bound of a
    # conformance fix compares, in both forms.
    ITA = """ita m
  version 0.1.0
  edition 0.5

sources
  mine "https://a.example"
    root "sha256:00"

needs
  dep from path "../dep"
    may Console[print]

replace
  own/kit 1.0.0 with from path "../kit"

trust
  own/kit 1 modules kit.core
    may Console[print]

labels
  Pii

trusted
  release

escapes
  checked per module 1

boundaries
  vendor
    may Console[print]

contracts
  m.f
    @console: Console[print]

run
  entry m
  max_memory 9
  grants
    http "https://a.example" get
      at most 5 per second
    files "data" read
"""
    TOML = """[package]
name = "t"
version = "0.1.0"
edition = "0.3"

[labels]
categories = ["Pii"]

[trusted]
modules = ["release"]

[escape_budget]
checked_per_module = 1

[boundaries]
vendor = ["Console[print]"]

[contracts]
"m.f" = ["@console: Console[print]"]

[run]
entry = "m"
max_memory = 9
grants = ["http:https://a.example:get"]
"""

    def __init__(self, gate, tmp, served=False, results=None):
        self.gate, self.tmp, self.results = gate, tmp, [] if results is None else results
        self.env = dict(os.environ, GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1", GIT_AUTHOR_NAME="t",
                        GIT_AUTHOR_EMAIL="t@example.invalid", GIT_COMMITTER_NAME="t",
                        GIT_COMMITTER_EMAIL="t@example.invalid")
        self.tools, self.repo = os.path.join(tmp, "tools"), os.path.join(tmp, "repo")
        os.makedirs(self.tools)
        os.makedirs(self.repo)
        self.binaries = []
        for role in ("old", "new"):
            path = os.path.join(self.tools, role)
            with open(path, "w", encoding="utf-8") as f:
                f.write(STAND_IN.format(python=sys.executable, role=role, here=self.tools))
            os.chmod(path, 0o755)
            self.binaries.append(front(os.path.join(self.tools, f"front-{role}"), path, role,
                                       shlex.quote(os.path.join(self.tools, "documents.json"))))
        self.git("init", "-q", "-b", "main")
        self.git("config", "maintenance.auto", "false")  # a `git gc` that it starts leaves the process group
        self.write(gate.SPEC, "## 7. Editions\n\n" + "".join(f"**Edition `{e}` is a preview** ...\n"
                                                             for e in ("0.3", "0.4", "0.5", "0.6"))
                   + self.PERMITS + "\n\n## 8. Next\n")
        self.write(self.NUMERICS, self.HEAD + self.QUOTE + f"\n\n{self.TWICE} {self.TWICE}\n\n" + self.RULES + "\n## 6. Next\n" + self.ARRAYS)
        self.write("docs/adr/0114-ranges.md", "# Ranges\n\n- Status: Accepted\n")
        self.write(gate.SEAL, 'pub const SEAL: &str = "[package]\\nedition = \\"0.1\\"\\n";\n')
        self.write(gate.LEDGER, "\n")
        self.write("CHANGELOG.md", "# Changelog\n")
        self.write(gate.MANIFEST, "impl Edition {\n    pub fn is_preview(self) -> bool {\n        match self {\n"
                   "            Edition::V0_1 | Edition::V0_2 => false,\n            Edition::V0_3 | Edition::V0_4 | "
                   "Edition::V0_5 | Edition::V0_6 => true,\n        }\n    }\n}\n")
        self.write(gate.CHANGES, f'schema = "{gate.SCHEMA}"\n')
        self.case("types/h")
        for part in ("examples/kept", "docs/std/examples/std.x/Kept", "scripts/security-hunt/fixtures/corpus/kept"):
            self.write(f"{part}/ita.una", "ita kept\n  version 0.1.0\n  edition 0.5\n\nrun\n  entry m\n  grants\n    console\n")
            self.write(f"{part}/src/main.una", "module m\n")
        self.case("types/k", body=self.BODY, expect=["error U5001 at src/main.una:9:3"])
        for path in gate.servers.SERVERS if served else ():
            name = path.split("/")[1]
            self.write(f"{path}/ita.una", f"ita {name}\n  version 0.1.0\n  edition 0.5\n\nrun\n  entry m\n  grants\n"
                                          "    serve \"http://127.0.0.1:1\"\n")
            self.write(f"{path}/src/main.una", f"-- key: {name}\nmodule m\n")
            self.write(f"{gate.servers.SCRIPTS}/{name}.jsonl", '{"at": 1, "connection": 1}\n{"at": 2, "connection": 2}\n')
        for name, manifest, text in (("m", "ita.una", self.ITA), ("t", "una.toml", self.TOML)):
            self.write(f"{gate.CONFORMANCE}/types/{name}/{manifest}", text)
            self.write(f"{gate.CONFORMANCE}/types/{name}/src/main.una", f"-- spec: spec/29 §5\n-- expect: ok\n-- key: {name}\nmodule m\n")
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "base")
        self.git("tag", "v0.5.7")
        self.git("tag", "v0.5.6")

    def git(self, *args):
        return subprocess.run(["git", "-C", self.repo, *args], check=True, env=self.env, capture_output=True, text=True).stdout

    def write(self, path, text):
        full = os.path.join(self.repo, path)
        os.makedirs(os.path.dirname(full), exist_ok=True)
        with open(full, "w", encoding="utf-8") as f:
            f.write(text)

    def remove(self, path):
        shutil.rmtree(os.path.join(self.repo, path), ignore_errors=True)

    def remove_file(self, path):
        if os.path.exists(os.path.join(self.repo, path)):
            os.remove(os.path.join(self.repo, path))

    def stable(self, edition, spec=True, code=True):
        """Ends the preview of an edition: its marker in the specification, its arm in the code."""
        for path, old, new, edit in (
                (self.gate.SPEC, f"**Edition `{edition}` is a preview** ...\n", "", spec),
                (self.gate.MANIFEST, f" | Edition::V{edition.replace('.', '_')} => true", " => true", code)):
            with open(os.path.join(self.repo, path), encoding="utf-8") as f:
                text = f.read()
            assert text.count(old) == 1
            if edit:
                self.write(path, text.replace(old, new))

    def case(self, path, edition="0.5", grant="", manifest="", body="module m\n", expect=("ok",), file="src/main.una"):
        """Writes a conformance case, with `-- key:` its name for the stand-ins."""
        where = f"{self.gate.CONFORMANCE}/{path}"
        name = path.split("/")[1]
        self.write(f"{where}/ita.una", f"ita {name}\n  version 0.1.0\n  edition {edition}\n{manifest}")
        lines = ["-- test: t", "-- spec: spec/29 §5", *(f"-- expect: {x}" for x in expect)]
        lines += [f"-- grant: {grant}"] if grant else []
        self.write(f"{where}/{file}", "\n".join(lines) + f"\n-- key: {name}\n" + body)

    def entry(self, path, edition, line=None, issue=7, **fields):
        """Adds an entry of preview-changes.toml and its rule 6 line."""
        text = f'\n[[change]]\ncase = "{path}"\nedition = "{edition}"\nissue = {issue}\n'
        text += "".join(f"{k} = {json.dumps(v, ensure_ascii=False)}\n" for k, v in fields.items())
        with open(os.path.join(self.repo, self.gate.CHANGES), "a", encoding="utf-8") as f:
            f.write(text)
        self.write("changelog.d/7-x.md", f"- **x** (#{issue}, a change of the edition `{edition}` preview; kind: "
                                         f"{line or fields['kind']})\n")

    @staticmethod
    def errors(*places, exit=None, file="src/main.una"):
        """The `una --json check` document with these errors, each "U0000 L:C"."""
        found = []
        for place in places:
            code, at = place.split(" ")
            line, column = (int(x) for x in at.split(":"))
            found.append({"code": code, "severity": "error", "message": "m",
                          "primary": {"file": file, "start": {"line": line, "col": column}}})
        return {"exit": (1 if found else 0) if exit is None else exit,
                "doc": {"schema": "una.diagnostics/1", "diagnostics": found}}

    def scenario(self, name, verdict, documents, edits=lambda: None, want=None, unwanted=None, base="v0.5.7",
                 builds=True, served=(), stages=2):
        """Runs both stages on the tag and the edited repository, with the stand-ins' documents by
        key, command and role, and records whether the verdict and the line wanted came, and no line
        unwanted. With `builds`, the stand-ins are the test builds of the servers too. The gate
        looks for the servers when a revision has a file of one, or else for `served`. With `stages` 1,
        stage 1 runs alone. A scenario of another share of the self-test (parts.py) does nothing."""
        if parts.skips(self.results, name):
            return
        with open(os.path.join(self.tools, "documents.json"), "w", encoding="utf-8") as f:
            json.dump(documents, f)
        self.git("checkout", "-q", "-f", "-B", "s", "v0.5.7")
        self.git("clean", "-q", "-fdx")
        edits()
        self.git("add", "-A")
        self.git("commit", "-q", "--allow-empty", "-m", "s")
        files = "\n".join(self.git("ls-tree", "-r", "--name-only", rev) for rev in (base, "HEAD"))
        if any(s + "/" in files for s in self.gate.servers.SERVERS):
            served = self.gate.servers.SERVERS
        log, failures, incomplete = [], [], []
        try:
            log, failures, incomplete = self.gate.compare(self.repo, base, "HEAD", tuple(self.binaries) if stages == 2 else None, 2,
                                                          hunt=lambda *_: ([], {}, ()),
                                                          tests=tuple(self.binaries) if builds else None,
                                                          served=served)
            got = "FAIL" if failures else "INCOMPLETE" if incomplete else "PASS"
        except self.gate.Unreadable as error:
            failures, got = [str(error)], "UNREADABLE"
        lines = log + failures + incomplete
        ok = (got == verdict and (want is None or any(want in line for line in lines))
              and (unwanted is None or not any(unwanted in line for line in lines)))
        self.results.append((name, ok, failures + incomplete + [f"verdict {got}"]))
