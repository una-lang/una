"""The one internal error that the preview gate compares (ADR 0144 G6; docs/release-gates.md §2,
"The preview gate", stage 2).

Exit code 3 makes a program INCOMPLETE, since two binaries that fail alike must never read as "no
change". The exception is a conformance case whose only expected error is U8001: it checks that
the compiler rejects a program with an internal error rather than pass it unverified. It is
compared when, with both binaries, `check`, `obligations` and `report` end with exit code 3 and a
`una.diagnostics` document whose only error is U8001 at the expected position, and `core` with
exit code 3 and a `una.core` document.

Cost: O(1) per command beyond reading its document.
"""

import json
import re

EXPECTED = re.compile(r"(?:\S+\.una: )?expect: error (U[0-9]{4}) at (\S+):([0-9]+):([0-9]+)")
COMMANDS = ("check", "obligations", "report", "core")


def expected(source, expect):
    """The place (file, line, column) of the U8001 that a conformance case expects as its only
    error, or None."""
    if source != "conformance":
        return None
    errors = [line for line in expect[0] if "expect: error " in line]
    m = EXPECTED.fullmatch(errors[0]) if len(errors) == 1 else None
    return (m[2], int(m[3]), int(m[4])) if m and m[1] == "U8001" else None


def document(place, command, code, text):
    """The document of a command that ends as the exception says, or None."""
    if place is None or code != 3 or command not in COMMANDS:
        return None
    try:
        doc = json.loads(text)
        schema = doc["schema"].split("/")[0]
        if command == "core":
            return doc if schema == "una.core" else None
        errors = [d for d in doc["diagnostics"] if d["severity"] == "error"]
        if schema != "una.diagnostics" or len(errors) != 1 or errors[0]["code"] != "U8001":
            return None
        at = errors[0]["primary"]
        return doc if (at["file"], at["start"]["line"], at["start"]["col"]) == place else None
    except (ValueError, KeyError, TypeError, AttributeError):
        return None


def one_sided(place, *results):
    """Whether some commands of the two binaries ended with exit code 3 and others did not."""
    if place is None:
        return False
    codes = {found[command][0] == 3 for found in results for command in COMMANDS}
    return len(codes) == 2


def self_test(fixture):
    """The exception and its limits, on the repository of fixture.py."""
    f = fixture
    internal = f.errors("U8001 6:1", exit=3)
    core = {"exit": 3, "doc": {"schema": "una.core/1", "complete": False}}

    def both(check=internal, **more):
        same = {"check": {"old": check, "new": check}, "obligations": {"old": check, "new": check},
                "report": {"old": check, "new": check}, "core": {"old": core, "new": core}}
        for name, value in more.items():
            same[name] = value
        return {"n": same}

    def case(expect=("error U8001 at src/main.una:6:1",)):
        return lambda: f.case("types/n", expect=list(expect))

    def check(name, verdict, documents, edits, want=None):
        f.scenario("internal error: " + name, verdict, documents, edits, want)
    check("the expected U8001 with both binaries is compared, and the log names the case", "PASS", both(), case(),
          "expects the internal error U8001: tests/conformance/types/n")
    check("U8001 at another position is INCOMPLETE", "INCOMPLETE", both(f.errors("U8001 7:1", exit=3)), case())
    check("U8001 with one binary only is INCOMPLETE", "INCOMPLETE",
          {"n": {k: {"new": v["new"]} for k, v in both()["n"].items()}}, case())
    check("U8001 of one command only is INCOMPLETE", "INCOMPLETE",
          both(report={"old": f.errors("U2001 6:1"), "new": f.errors("U2001 6:1")}), case())
    check("U8001 beside a second error is INCOMPLETE", "INCOMPLETE",
          both(f.errors("U8001 6:1", "U2001 7:1", exit=3)), case())
    check("U8001 that the case does not expect is INCOMPLETE", "INCOMPLETE", both(), case(["error U2001 at src/main.una:6:1"]))
    check("U8001 expected beside another error is INCOMPLETE", "INCOMPLETE", both(),
          case(["error U8001 at src/main.una:6:1", "error U2001 at src/main.una:7:1"]))
    check("`core` with no document is INCOMPLETE", "INCOMPLETE",
          both(core={"old": {"exit": 3, "raw": ""}, "new": {"exit": 3, "raw": ""}}), case())
    check("a signal is INCOMPLETE", "INCOMPLETE",
          both({"signal": 6}), case())
