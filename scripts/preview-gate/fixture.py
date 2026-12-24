"""A small repository and two stand-in binaries for the self-tests of the preview gate's kinds
(addition.py, moved_error.py, internal_error.py) and scope. scripts/preview-gate.py --self-test
runs them; nothing here is read by a run of the gate."""

import json
import os
import subprocess
import sys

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
default = {{"check": {{"schema": "una.diagnostics/1", "diagnostics": []}},
           "obligations": {{"schema": "una.obligations/1", "obligations": []}},
           "report": {{"schema": "una.report/3", "native": {{"linker": ROLE}}}},
           "core": {{"schema": "una.core/1", "modules": []}},
           "run": {{"schema": "una.run/1", "status": "ok", "output": [], "trace": []}},
           "test": {{"schema": "una.test/2", "tests": []}}}}
out = documents.get(key, {{}}).get(command, {{}}).get(ROLE, default[command])
if "signal" in out:
    os.kill(os.getpid(), out["signal"])
if "raw" in out:
    sys.stdout.write(out["raw"])
    sys.exit(out["exit"])
doc = out.get("doc", out)
print(json.dumps(doc))
sys.exit(out["exit"] if "doc" in out else 0)
'''


class Fixture:
    """The repository, whose tag v0.5.7 has the cases `types/h` and `types/k`."""

    NUMERICS = "docs/spec/29-numerics.md"
    QUOTE = "Ranges with float bounds are syntax errors until a later step."
    PERMITS = "A later release may also accept the constructs of `spec/29`."
    HEAD = "# Numerics\n\n"
    RULES = "## 5. Order\n\n1. **Order.** A rule.\n2. **Named.** (ADR 0114 rule 1.) A rule.\n"
    NUMERICS_AFTER = HEAD + RULES + "7. **Ranges.** (ADR 0114 rule 1.) A range.\n\n## 6. Next\n"
    # Line 9 is inside `f`, line 12 inside `g`, with the four lines that `case` writes first.
    BODY = "module m\n\npub f() -> Int\n=\n  1\n\npub g() -> Int\n=\n  2\n"

    def __init__(self, gate, tmp):
        self.gate, self.tmp, self.results = gate, tmp, []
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
            self.binaries.append(path)
        self.git("init", "-q", "-b", "main")
        self.write(gate.SPEC, "## 7. Editions\n\n" + "".join(f"**Edition `{e}` is a preview** ...\n"
                                                             for e in ("0.3", "0.4", "0.5", "0.6"))
                   + self.PERMITS + "\n\n## 8. Next\n")
        self.write(self.NUMERICS, self.HEAD + self.QUOTE + "\n\n" + self.RULES + "\n## 6. Next\n")
        self.write("docs/adr/0114-ranges.md", "# Ranges\n")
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
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "base")
        self.git("tag", "v0.5.7")

    def git(self, *args):
        subprocess.run(["git", "-C", self.repo, *args], check=True, env=self.env, capture_output=True)

    def write(self, path, text):
        full = os.path.join(self.repo, path)
        os.makedirs(os.path.dirname(full), exist_ok=True)
        with open(full, "w", encoding="utf-8") as f:
            f.write(text)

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

    def scenario(self, name, verdict, documents, edits=lambda: None, want=None):
        """Runs both stages on the tag and the edited repository, with the stand-ins' documents by
        key, command and role, and records whether the verdict and the line wanted came."""
        with open(os.path.join(self.tools, "documents.json"), "w", encoding="utf-8") as f:
            json.dump(documents, f)
        self.git("checkout", "-q", "-f", "-B", "s", "v0.5.7")
        self.git("clean", "-q", "-fdx")
        edits()
        self.git("add", "-A")
        self.git("commit", "-q", "--allow-empty", "-m", "s")
        log, failures, incomplete = [], [], []
        try:
            log, failures, incomplete = self.gate.compare(self.repo, "v0.5.7", "HEAD", tuple(self.binaries), 2,
                                                          hunt=lambda *_: ([], {}, ()))
            got = "FAIL" if failures else "INCOMPLETE" if incomplete else "PASS"
        except self.gate.Unreadable as error:
            failures, got = [str(error)], "UNREADABLE"
        ok = got == verdict and (want is None or any(want in line for line in log + failures + incomplete))
        self.results.append((name, ok, failures + incomplete + [f"verdict {got}"]))
