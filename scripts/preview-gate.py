#!/usr/bin/env python3
"""The preview gate (ADR 0121 rule 12, ADR 0144 G6, docs/release-gates.md §2 "The preview gate").

Two stages, both of which must pass (ADR 0144 G6 item 4):

1. The expectations diff (ADR 0121 rule 12). Compares the expected outputs of every conformance
   case of editions 0.3, 0.4 and 0.5 (and of any edition `spec/13 §7` marks as a preview) between
   the previous release's tag (BASE) and a candidate commit, from git objects alone, and fails on
   a change that no justification names. The `build` gate's conformance run holds every case's
   expectations to the candidate's actual results, and the base tag's run held them to the
   base's, so a diff of the expectations is a diff of the results as far as the directives of
   docs/compiler/testing.md §2 state them.
2. The differential (ADR 0144 G6 items 1 to 3 and 5; scripts/preview-gate/differential.py). The
   previous release's `una` and the candidate's run on one corpus, and their outputs are compared
   byte for byte, minus the volatile fields of scripts/preview-gate/volatile.txt. A difference
   needs a justification as a change of stage 1 does. A wall-clock `unknown` that persists after
   one re-run makes the gate INCOMPLETE (exit code 3), never PASS.

What it reads, at BASE and at the candidate:
  tests/conformance/                       the cases, their directives and their files
  tests/conformance/preview-changes.toml   the justifications (schema una.preview-changes/1)
  docs/spec/13-diagnostics-and-abi.md      the preview editions ("**Edition `X` is a preview**")
  crates/una-cli/tests/common/hermetic.rs  the edition of a loose case (the test seal, SEAL)
  crates/una-project/src/ledger.rs         the ledger's constructs and unsettled points
  CHANGELOG.md and changelog.d/            the rule 6 entries of the window
  crates/una-project/src/manifest.rs       `Edition::is_preview`, which gives each edition its mode;
                                           a function that the gate cannot read stops it (exit 2)
  verification.lock, docs/reviews/         the evidence of a stable edition's entries, with the
                                           merge commits since BASE and their changelog fragments

The mode of an edition (scripts/preview-gate/stable.py): a preview at BASE and at the candidate has
the kinds below. One that is stable at the candidate has those of ADR 0144 rule 19 alone,
`soundness-fix`, `security-fix`, `conformance-fix` and `solver`, each with a card and a review that
the gate checks in git; at the flip, where BASE still marks it as a preview, the report's
`edition.preview` and `edition.preview_constructs` are left out for editions 0.3 to 0.5. One that is
stable at BASE and a preview at the candidate stops the gate (exit 2), and so does, once an edition
of G6 is no longer a preview, a marker of `spec/13 §7` that `is_preview` does not confirm, or the
reverse. A stable edition has neither `looser` nor `previous-internal-error` (below). The warning
U7017 and the justification "retired (ADR 0145)" are not built: either difference fails.

The rule, per case of an edition at BASE (those of G6, and those that BASE or the candidate marks
as a preview):
  - same path, same edition, same expectations: unchanged;
  - same path, other expectations, or other edition: a change;
  - same path, same expectations, but an edited source (B2 of Owner decision 83): a change. Any
    file of the case added, removed or changed counts, except, in a `.una` file, lines that are
    only an ordinary comment (`--`, which includes the directive block; a doc comment `---` is
    source, since `una contract` shows it);
  - gone from its path: a rename when exactly one new case has byte-identical files and the same
    edition, which passes; otherwise a change;
  - every change needs one entry of preview-changes.toml added since BASE, of a kind that the
    edition allows and that holds (below); an entry that names no change fails too.

The kinds of justification of a preview edition (ADR 0121 rule 12):
  u7007     the candidate expects U7007 at the case (a deletion needs none), and `ref` is a
            construct of the ledger
  unsettled `ref` is an unsettled point of the ledger at BASE and at the candidate (rule 5: a
            point is declared only when its construct lands, never later)
  fix       a rule 6 entry of the window cites the issue and says `kind: ... soundness ...` or
            `kind: ... security ...`
  stricter  the candidate expects errors, every error code of BASE stays, and at least one is
            added (rule 5, "an added error"); not for a deleted case
  reformat  only the source changed and the expectations did not (B2); not for a deleted case
  conformance-fix
            the implementation is made to meet the specification, or a test fixture keeps testing
            the same rule after such a fix (ADR 0121 amendment of 2026-12-22, Owner decision
            188): `ref` names a spec rule, `spec/NN §N` (optionally followed by ` rule N`), whose
            file, section and numbered rule both BASE's and the candidate's docs/spec have (the
            rule it restores was there before the fix; #3478), and its rule 6 line names that
            rule exactly (`spec/13 §70` does not name `spec/13 §7`)
  addition  (ADR 0121, amendment of 2026-12-23, item 1) a new conformance case of a construct that
            the previous release does not implement and so refuses: `ref` is the candidate's spec
            rule that defines it, `quotes` the sentences of the tag's specification that say it is
            not implemented yet; the case holds no grant but `console` (addition.py)
  looser    (ADR 0121, amendment of 2026-12-26, item 1) the previous release refuses the program, and the
            candidate accepts it or refuses it with fewer errors, each of a code that the previous
            release reports in the same declaration: `ref` is the candidate's spec rule that makes
            it valid, which the rule 6 line names (looser.py)
  moved-error
            (ADR 0121, amendment of 2026-12-23, item 2) both releases refuse the program and
            errors change place: `ref` is the candidate's spec rule that gives the new place,
            `moves` lists each pair whose place differs and `added` each error in no pair
            (moved_error.py)
  added-library-function
            (ADR 0121, amendment of 2026-12-29, item 1) one entry for an edition, with `case` "*": `functions` names
            the library functions that the candidate adds, which the Core export of every program lists; its ledger
            and the rule `ref` show that they are of that edition or an earlier one, and no program mentions one;
            with those signatures out, each export is the previous release's byte for byte (library.py)
  lock-encoding
            (the same amendment, items 2 and 3) the name of the encoding in the case's `ita.lock` is all that
            changes, and each release gives the same results on its own lock; or a new case whose lock names
            the encoding of another edition, which both releases refuse there: `ref` is the candidate's spec
            rule that gives the encoding, which the rule 6 line names (encoding.py)
An entry of kind `fix` or `conformance-fix` may also name an internal error of the previous
release alone on a new case, `previous-internal-error`, with `obligations` and `written`: the
case is then a difference that the entry justifies, not INCOMPLETE (previous_error.py).
While it is a preview, edition 0.3 keeps its own terms (rule 13): only `stricter`, `fix`, `reformat`, `moved-error`,
`addition` and `looser` with `permits`, and `conformance-fix` where no result changes. Every kind
needs a rule 6 entry of the window (strict, D of Owner decision 83): one line that cites the
issue, names the edition's preview (the edition in backquotes and the word "preview") and says
`kind:` with the kind's word: `soundness` or `security` for fix, `stricter`, `U7007`,
`unsettled`, `reformat`, `conformance fix`, `addition`, `moved error`, `looser`, `added library function` or
`lock encoding`. The `kind:` clause is the text after `kind:` up to
`)`, the line's end or the next `kind:`, and an item of it, between commas or semicolons, must
begin with the word as a whole token, in backquotes or not, so "kind: soundness fix, not a
conformance fix" says no conformance fix, and "looser-ish" is not looser.

The bound of `conformance-fix` (ADR 0121 amendment of 2026-12-22, item 3; item 6 of the
amendment of 2026-12-10, the rule 6 kind "looser"; #3478), at both stages:
  - a case refused at BASE (an `error` expectation other than a run-time fault, U6xxx) that the
    candidate does not refuse, or a program whose `una check` reports an error with the previous
    binary and none with the candidate's, needs a rule 6 line of the entry whose `kind:` clause
    also says `looser`: that line and the spec rule of `ref` are what the gate can check of
    "except where the spec says it is valid"; whether the rule makes the program valid is
    review's;
  - a case or program that gains authority or trust fails, with no exception: a spec of its
    `grant:` directives, of its manifests' grants (each with its limit lines), `may` ceilings,
    trusted modules, escapes, sources, replacements or anything the gate does not know
    (`manifest_grants`; a dependency's manifest inside the case counts too) at the candidate
    that BASE's have not, or a boundary or a lock that BASE has alone (`manifest_limits`); a program
    that BASE has not, new or renamed, gains every spec it has. A program of the hunt's slice is
    read from its generated files. Where the candidate has no such program, its grants are
    unknown, so a conformance fix of it fails, as one of a deleted case, or of one moved to
    another edition, does. Labels are review's.
Item 3 bounds conformance fixes only, and rule 17 lets a soundness or security fix change any
edition, so `fix` is not bound so.

A difference of stage 2 is justified by the entry of its program: `case` is the path under
tests/conformance of a conformance case, and the path in the repository of any other program
(such as `examples/hello`). `fix`, `conformance-fix`, `u7007` and `unsettled` hold as in stage 1 (u7007: the
candidate's `una check` reports U7007 on the program); `stricter` holds when the candidate's
`una check` keeps every error code of the previous binary and adds one; `reformat` never
justifies a difference of behavior.

Cost: stage 1 is O(c + b) for c cases and b bytes of directive blocks read, one hash-map lookup
per case; stage 2 is O(p) for p corpus programs, times two binaries.

Fail closed (review of #3385): a command whose output is not the `una` JSON document of its kind
makes its program INCOMPLETE (differential.py); when a part of the corpus of G6 item 2 is
missing (the hunt's fixed slice: `hunt_slice.py`), or a run that G6 item 3 asks for is (a package
that grants `serve`, #3389), stage 2 is INCOMPLETE, never PASS; and with
--base-una-override (the previous release's `una` is not its digest-checked archive), the binary
must report, in `una --json --version`, the base's version and either a commit that is the base
tag's or a SHA-256 that docs/validation/<version>.md at the tag records; otherwise the run is
unchecked, which is INCOMPLETE, never PASS.

Usage:
  scripts/preview-gate.py [--repo DIR] [--base TAG] [--candidate REV]
                          (--base-una PATH [--base-una-override] --candidate-una PATH [--jobs N]
                           [--base-test-una PATH --candidate-test-una PATH]
                           | --expectations-only)
  scripts/preview-gate.py --print-base [--repo DIR] [--candidate REV]
  scripts/preview-gate.py --self-test [--self-test-jobs N]
Exit code: 0 PASS, 1 FAIL, 2 could not compare (a usage error or an input that cannot be read),
3 INCOMPLETE (a wall-clock `unknown` or a time-out persisted after one re-run, a command gave no
`una` document, a part of the corpus is missing, or the previous `una` is unchecked). With
--expectations-only, stage 2 does not run and the result is never a PASS of the gate: it exits 0
on a stage 1 PASS and says that stage 2 did not run.

The self-test runs its groups of tests in parts (scripts/preview-gate/parts.py), at most N at once: 4, or
half the cores of the machine when that is less, unless --self-test-jobs says another number. Its output
is the same for every N. A part that crashes, hangs or gives no result fails it. A failure names its
part and the command that runs that part alone, which exits 1 when a test of the part fails.
"""

import argparse
import collections
import contextlib
import hashlib
import io
import json
import os
import re
import subprocess
import sys
import tempfile
import time
import tomllib
import traceback

sys.dont_write_bytecode = True  # the gate's clone stays exact
os.environ["GIT_NO_REPLACE_OBJECTS"] = "1"  # every git of the gate reads the objects, not `refs/replace`
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "preview-gate"))
import addition  # noqa: E402
import differential  # noqa: E402
import encoding  # noqa: E402
import fixture  # noqa: E402
import internal_error  # noqa: E402
import library  # noqa: E402
import looser  # noqa: E402
import moved_error  # noqa: E402
import parts  # noqa: E402
import previous_error  # noqa: E402
import servers  # noqa: E402
import stable  # noqa: E402
import hunt_slice  # noqa: E402
import manifest as manifest_reader  # noqa: E402

CONFORMANCE = "tests/conformance"
CHANGES = CONFORMANCE + "/preview-changes.toml"
SPEC = "docs/spec/13-diagnostics-and-abi.md"
SEAL = "crates/una-cli/tests/common/hermetic.rs"
LEDGER = "crates/una-project/src/ledger.rs"
MANIFEST = "crates/una-project/src/manifest.rs"
SCHEMA = "una.preview-changes/1"
# The kinds of a preview edition; those of a stable one are `stable.KINDS`.
KINDS = ("u7007", "unsettled", "fix", "stricter", "reformat", "conformance-fix", "addition", "moved-error", "looser",
         library.KIND, encoding.KIND)
# The kinds of ADR 0121's amendments of 2026-12-23 and of 2026-12-26, each checked by a module of its own.
CHECKS = {"addition": addition, "moved-error": moved_error, "looser": looser}
# Those of its amendment of 2026-12-29: the first covers an edition, and the second a case at both of its versions.
WINDOW = {library.KIND: library, encoding.KIND: encoding}
# The kinds whose rule 6 line also names the spec rule of `ref`.
NAMES_RULE = ("conformance-fix", "looser", *WINDOW)
Context = collections.namedtuple("Context", "entry edition path base cand base_rev old new")
EDITIONS = ("0.3", "0.4", "0.5")  # ADR 0144: the editions of G6, previews or not
# ADR 0121 rule 13; a `conformance-fix` there keeps `no_result_changes` too.
NARROW_EDITIONS = {"0.3": ("stricter", "fix", "reformat", "addition", "moved-error", "looser", "conformance-fix")}
DIRECTIVES = ("expect", "grant", "pending")
OUTCOMES = ("ok", "tier0-ok", "run-output", "test-pass", "test-fail")
RELEASE_TAG = re.compile(r"v([0-9]+)\.([0-9]+)\.([0-9]+)")
EDITION = re.compile(r"[0-9]+\.[0-9]+")
PREVIEW_MARK = re.compile(r"\*\*Edition `([0-9]+\.[0-9]+)` is a preview\*\*")
DIRECTIVE = re.compile(r"-- ([a-z][a-z0-9-]*): (.*)")
ERROR = re.compile(r"error (U[0-9]{4}) at \S+")
# The word that the `kind:` clause of a rule 6 line names, per kind (D of Owner decision 83).
KIND_WORDS = {"fix": r"(?:soundness|security)", "stricter": "stricter", "u7007": "U7007",
              "unsettled": "unsettled", "reformat": "reformat", "conformance-fix": "conformance fix",
              "addition": "addition", "moved-error": "moved error", "looser": "looser",
              library.KIND: "added library function", encoding.KIND: "lock encoding"}

KIND_TEXT = {"fix": "soundness or security", "stricter": "stricter", "u7007": "U7007",
             "unsettled": "unsettled", "reformat": "reformat", "conformance-fix": "conformance fix",
              "addition": "addition", "moved-error": "moved error", "looser": "looser",
              library.KIND: "added library function", encoding.KIND: "lock encoding"}
# The spec rule that a conformance fix restores (ADR 0121, amendment of 2026-12-22).
SPEC_RULE = re.compile(r"spec/([0-9]{2}) §([0-9]+)(?: rule ([0-9]+))?")
# A `kind:` clause: the text after `kind:` up to `)`, the line's end or the next `kind:`.
KIND_CLAUSE = re.compile(r"\bkind:((?:(?!\bkind:)[^)\n])*)", re.IGNORECASE)
# A `grant:` directive of a case, as `directives` keeps it: `grant: <spec>` in a single file,
# `<file>: grant: <spec>` in a package.
GRANT_LINE = re.compile(r"(?:.*?\.una: )?grant: (.*)")


def says_kind(line, word):
    """Whether a `kind:` clause of the line has an item, between commas or semicolons, that
    begins with the word, in backquotes or not, as a whole token (L3 of the review of #3469:
    "not a conformance fix" says none; review of #3488: "looser-ish" is not looser)."""
    return any(re.match(word + r"(?![\w-])", item.strip().lstrip("`"), re.IGNORECASE)
               for m in KIND_CLAUSE.finditer(line) for item in re.split(r"[,;]", m.group(1)))


def names_rule(line, ref):
    """Whether the line names the spec rule `ref` exactly: `spec/13 §7` is not named by
    `spec/13 §70`, `spec/13 §7a`, `spec/13 §7.2`, `spec/13 §7 rule 2` or `xspec/13 §7` (L1 of
    the review of #3469, L2 of the review of #3488)."""
    tail = r"(?![0-9A-Za-z])(?!\.[0-9])" + ("" if " rule " in ref else r"(?! rule [0-9])")
    return re.search(r"(?<!\w)" + re.escape(ref) + tail, line) is not None


class Unreadable(Exception):
    """An input the gate cannot read: never a PASS."""


def spec_rule(tree, ref, which="the candidate"):
    """Why `ref` is not a spec rule of the tree, or None: `spec/NN §N` names a file
    docs/spec/NN-*.md with a heading `## N.`, and a trailing ` rule R` a line `R. ` of that
    section, which ends at the next `## ` heading (a conformance fix, ADR 0121 amendment of
    2026-12-22; L2 of the review of #3469)."""
    m = SPEC_RULE.fullmatch(ref)
    if not m:
        return "`ref` is not a spec rule, `spec/NN §N` or `spec/NN §N rule N`"
    files = [p for p in tree.blobs if p.startswith(f"docs/spec/{m[1]}-") and p.endswith(".md")]
    if len(files) != 1:
        return f"{which} has no single docs/spec/{m[1]}-*.md"
    text = tree.text(files[0])
    head = re.search(rf"^## {m[2]}\.", text, re.MULTILINE)
    if not head:
        return f"{files[0]} of {which} has no section {m[2]}"
    if m[3] is not None:
        end = re.compile(r"^## ", re.MULTILINE).search(text, head.end())
        section = text[head.end():end.start() if end else len(text)]
        if not re.search(rf"^{m[3]}\. ", section, re.MULTILINE):
            return f"section {m[2]} of {files[0]} of {which} has no rule {m[3]}"
    return None


def spec_rule_both(base, cand, base_rev, ref):
    """Why `ref` is not a spec rule of both revisions, or None: the rule a conformance fix
    restores was in the specification before the fix, so a rule written in the window cannot be
    "restored" (M2 of the review of #3469, #3478)."""
    problem = spec_rule(cand, ref)
    if problem is None:
        problem = spec_rule(base, ref, f"the base {base_rev}")
        if problem is not None:
            problem += ": the rule a conformance fix restores must be in the specification before it"
    return problem


def extra_fields(entry):
    """The fields that an entry has beyond the five, each of its shape: those of a kind of CHECKS,
    those of a kind of a stable edition, and those of an internal error of the previous release alone."""
    kind = entry.get("kind")
    known = {**CHECKS, **WINDOW}[kind].FIELDS if kind in CHECKS or kind in WINDOW else stable.FIELDS if kind in stable.KINDS else {}
    return previous_error.fields(entry) | {
        k for k, shape in known.items() if isinstance(entry.get(k), shape) and not isinstance(entry.get(k), bool)
            and (shape is not list or all(isinstance(x, str) for x in entry[k]))}


def terms(e, edition, changelog, previews):
    """Why an entry of a kind of CHECKS or of WINDOW does not keep what every kind keeps, or None. These kinds are
    for a preview edition alone (ADR 0121, amendment of 2026-12-23, items 1, 1 (h) and 2, and its later ones)."""
    if edition not in previews:
        return f"edition {edition} is not a preview at both revisions: a stable edition has no {KIND_WORDS[e['kind']]}"
    allowed = NARROW_EDITIONS.get(edition, KINDS)
    if e["kind"] not in allowed:
        return f"edition {edition} allows only {', '.join(allowed)} (ADR 0121 rule 13)"
    return rule6(e, edition, changelog)


def rule6_lines(e, edition, changelog):
    """The rule 6 lines of the window that hold for the entry (D of Owner decision 83; a
    conformance fix's line also names its spec rule, exactly)."""
    kind = e["kind"]
    return [line for line in changelog
            if re.search(rf"#{e['issue']}(?![0-9])", line) and f"`{edition}`" in line
            and "preview" in line and says_kind(line, KIND_WORDS[kind])
            and (kind not in NAMES_RULE or names_rule(line, e["ref"]))]


def rule6(e, edition, changelog):
    """Why no rule 6 line of the window holds for the entry, or None."""
    if not rule6_lines(e, edition, changelog):
        named = e["ref"] if e["kind"] in NAMES_RULE else ""
        return (f"no rule 6 entry of the window cites #{e['issue']}, names the edition `{edition}` "
                f"preview and says `kind:` {KIND_TEXT[e['kind']]}"
                + (f" and the spec rule {named}" if named else ""))
    return None


def bound(loosens, gained, lines):
    """Why a `conformance-fix` entry does not keep its bound, or None (ADR 0121 amendment of
    2026-12-22, item 3; #3478). `loosens`: a refused program becomes accepted; `gained`: the
    grant specs the case or program gains, or None when they are unknown; `lines`: the changelog
    lines that hold for the entry."""
    if gained is None:
        return ("the candidate has no program of this path, so its grants are unknown and the entry cannot "
                "be held to its bound (ADR 0121 amendment of 2026-12-22, item 3)")
    if gained:
        return (f"it gains the grant {', '.join(sorted(gained))}, which widens authority: a "
                "conformance fix never does (ADR 0121 amendment of 2026-12-22, item 3)")
    if loosens and not any(says_kind(line, "looser") for line in lines):
        return ("a refused program becomes accepted, and no rule 6 line of the entry also says "
                "`kind:` looser (ADR 0121 amendment of 2026-12-10, item 6; amendment of "
                "2026-12-22, item 3)")
    return None


def git(repo, *args, data=None):
    proc = subprocess.run(["git", "-C", repo, *args], input=data, capture_output=True)
    if proc.returncode != 0:
        raise Unreadable(f"git {' '.join(args)}: {proc.stderr.decode(errors='replace').strip()}")
    return proc.stdout


class Tree:
    """The files of one revision, read through one `git cat-file --batch` per batch of blobs."""

    def __init__(self, repo, rev):
        self.repo = repo
        self.rev = rev
        self.commit = git(repo, "rev-parse", "--verify", rev + "^{commit}").decode().strip()
        self.blobs = {}  # path -> blob id, for every file of the revision
        self.odd = []  # the paths that are no regular file: a symbolic link, a submodule
        out = git(repo, "ls-tree", "-r", "-z", "--full-tree", self.commit)
        for record in out.split(b"\0"):
            if not record:
                continue
            meta, path = record.split(b"\t", 1)
            mode, kind, blob = meta.split(b" ")
            if mode not in (b"100644", b"100755"):
                self.odd.append(path.decode("utf-8", "surrogateescape"))
            if kind == b"blob":
                self.blobs[path.decode("utf-8", "surrogateescape")] = blob.decode()
        self.cache = {}

    def read_many(self, paths):
        wanted = [p for p in paths if p not in self.cache and p in self.blobs]
        if wanted:
            data = git(self.repo, "cat-file", "--batch",
                       data="".join(self.blobs[p] + "\n" for p in wanted).encode())
            at = 0
            for path in wanted:
                header_end = data.index(b"\n", at)
                size = int(data[at:header_end].split(b" ")[2])
                self.cache[path] = data[header_end + 1:header_end + 1 + size]
                at = header_end + 1 + size + 1
        return {p: self.cache.get(p) for p in paths}

    def read(self, path):
        return self.read_many([path])[path]

    def text(self, path, required=True):
        data = self.read(path)
        if data is None:
            if required:
                raise Unreadable(f"{self.rev}: no {path}")
            return None
        try:
            return data.decode("utf-8")
        except UnicodeDecodeError as error:
            raise Unreadable(f"{self.rev}: {path} is not UTF-8 ({error})") from None


def preview_editions(tree):
    return set(PREVIEW_MARK.findall(tree.text(SPEC)))


# `Edition::is_preview`, read as scripts/adr-classification.py reads it (#3361).
IS_PREVIEW = re.compile(r"fn is_preview\(self\) -> bool \{(.*?)\n    \}", re.DOTALL)
TRUE_ARM = re.compile(r"((?:Edition::V\d+_\d+\s*\|?\s*)+)=>\s*true")


# An `is_preview` with no preview edition: every arm is `false`.
ALL_FALSE = re.compile(r"\s*match self \{\s*(?:(?:Edition::V\d+_\d+\s*\|?\s*)+=>\s*false,\s*)+\}\s*")


def marked_previews(tree):
    """The editions that `Edition::is_preview` returns true for at this revision, or None when the
    function cannot be read."""
    body = IS_PREVIEW.search(tree.text(MANIFEST, required=False) or "")
    arms = TRUE_ARM.findall(body.group(1)) if body else []
    if body and ALL_FALSE.fullmatch(body.group(1)):
        return set()
    return {".".join(v) for v in re.findall(r"V(\d+)_(\d+)", arms[0])} if len(arms) == 1 else None


def check_override(repo, base_tag, base_commit, una):
    """None when a `una` that stands in for the previous release's archive is tied to its tag;
    otherwise why it is unchecked (M3 of the review of #3385). It must report the tag's version in
    `una --json --version`, and either a commit that is the tag's or a SHA-256 of its file that
    docs/validation/<version>.md at the tag records."""
    version = base_tag[1:]
    try:
        proc = subprocess.run([una, "--json", "--version"], capture_output=True, timeout=60,
                              stdin=subprocess.DEVNULL)
        doc = json.loads(proc.stdout) if proc.returncode == 0 else None
    except (OSError, subprocess.TimeoutExpired, ValueError):
        doc = None
    if not isinstance(doc, dict) or doc.get("schema") != "una.version/1":
        return "`una --json --version` gave no una.version/1 document"
    if doc.get("version") != version:
        return f"it reports version {doc.get('version')!r}, not {version!r} of {base_tag}"
    commit = doc.get("commit")
    if commit is not None:
        if isinstance(commit, str) and len(commit) >= 7 and base_commit.startswith(commit):
            return None
        return f"it reports commit {commit!r}, not {base_commit} of {base_tag}"
    with open(una, "rb") as f:
        digest = hashlib.sha256(f.read()).hexdigest()
    record = git(repo, "show", f"{base_tag}:docs/validation/{version}.md").decode("utf-8", "replace") \
        if subprocess.run(["git", "-C", repo, "cat-file", "-e", f"{base_tag}:docs/validation/{version}.md"],
                          capture_output=True).returncode == 0 else ""
    if digest in record:
        return None
    return (f"it reports no commit, and docs/validation/{version}.md at {base_tag} does not record "
            f"its sha256 {digest}, so it cannot be tied to {base_tag}")


def served_editions(una):
    """The editions that the previous release's `una` serves, from the `editions:` line of its
    `una --version`. A line that cannot be read, or without an edition of EDITIONS, stops the
    gate."""
    try:
        proc = subprocess.run([una, "--version"], capture_output=True, timeout=60, stdin=subprocess.DEVNULL)
        text = proc.stdout.decode("utf-8", "replace") if proc.returncode == 0 else ""
    except (OSError, subprocess.TimeoutExpired):
        text = ""
    lines = re.findall(r"^editions: (.*)$", text, re.MULTILINE)
    served = [e.strip() for e in lines[0].split(",")] if len(lines) == 1 else []
    if not served or not all(EDITION.fullmatch(e) for e in served):
        raise Unreadable(f"`{una} --version` has no single `editions:` line to read")
    missing = [e for e in EDITIONS if e not in served]
    if missing:
        raise Unreadable(f"{una} does not serve edition {', '.join(missing)}, which stage 2 compares")
    return set(served)


def loose_edition(tree):
    """The edition of a loose case: that of the test seal, the manifest above every loose file
    that the conformance runner checks (docs/compiler/testing.md §2)."""
    text = tree.text(SEAL)
    start = text.find("pub const SEAL")
    end = text.find(";", start)
    if start < 0 or end < 0:
        raise Unreadable(f"{tree.rev}: {SEAL} has no `pub const SEAL ... ;`")
    found = set(re.findall(r'edition = \\"([0-9]+\.[0-9]+)\\"|edition ([0-9]+\.[0-9]+)', text[start:end]))
    editions = {a or b for a, b in found}
    if len(editions) != 1:
        raise Unreadable(f"{tree.rev}: the seal of {SEAL} names {len(editions)} editions, not one")
    return editions.pop()


def manifest_edition(una_toml, ita_una, where):
    if ita_una is not None:
        found = re.findall(r"^\s+edition\s+(\S+)\s*$", ita_una, re.MULTILINE)
        if len(found) != 1 or not EDITION.fullmatch(found[0]):
            raise Unreadable(f"{where}/ita.una: no single edition line")
        return found[0]
    try:
        package = tomllib.loads(una_toml).get("package", {})
        found = package.get("edition") if isinstance(package, dict) else None
    except tomllib.TOMLDecodeError:
        # A case of a una.toml that does not parse: its edition line is read alone.
        lines = re.findall(r'^\s*edition\s*=\s*"([^"]*)"\s*$', una_toml, re.MULTILINE)
        found = lines[0] if len(lines) == 1 else None
    if found is None and "edition" not in una_toml:
        return "0.1"  # spec/13 §7: a una.toml with no edition is edition 0.1
    if not isinstance(found, str) or not EDITION.fullmatch(found):
        raise Unreadable(f"{where}/una.toml: no single edition")
    return found


def directives(data, where):
    """The expectations of a case file: its leading directive block, as testing.md §2 reads it,
    without `test` and `spec`. Error lines and the other non-ordered lines form a sorted tuple,
    and `run-output` lines keep their order."""
    if data.startswith(b"\xef\xbb\xbf"):
        data = data[3:]
    kept, outputs = [], []
    for raw in data.split(b"\n"):
        try:
            line = raw.rstrip(b"\r").decode("utf-8")
        except UnicodeDecodeError:
            raise Unreadable(f"{where}: the directive block is not UTF-8") from None
        m = DIRECTIVE.fullmatch(line)
        if not m:
            break
        if m.group(1) not in DIRECTIVES:
            continue
        entry = f"{m.group(1)}: {m.group(2)}"
        (outputs if m.group(2).startswith("run-output ") else kept).append(entry)
    return tuple(sorted(kept)), tuple(outputs)


Case = collections.namedtuple("Case", "path edition files expect")


def cases(tree):
    """Every conformance case of a revision, by its path under tests/conformance."""
    prefix = CONFORMANCE + "/"
    paths = [p for p in tree.blobs if p.startswith(prefix)]
    rel = {p: p[len(prefix):] for p in paths}
    dirs = set()
    for p in paths:
        parts = rel[p].split("/")
        if any(part.startswith(".") for part in parts):
            continue
        if len(parts) >= 3 and parts[-1] in ("una.toml", "ita.una"):
            dirs.add("/".join(parts[:-1]))
    members = collections.defaultdict(dict)
    singles = {}
    lost = []
    for p in paths:
        parts = rel[p].split("/")
        if len(parts) < 2:
            continue  # the directory's own README.md and preview-changes.toml
        owner = next(("/".join(parts[:i]) for i in range(2, len(parts))
                      if "/".join(parts[:i]) in dirs), None)
        if owner is not None:
            members[owner][rel[p][len(owner) + 1:]] = tree.blobs[p]
        elif len(parts) == 2 and parts[1].endswith(".una"):
            singles[rel[p]] = p
        else:
            lost.append(p)
    if lost:
        raise Unreadable(f"{tree.rev}: {len(lost)} files under {CONFORMANCE} are in no case, the first {lost[0]}")
    loose = loose_edition(tree)
    reads = [prefix + d + "/" + f for d, files in members.items() for f in files
             if f.endswith(".una") or f in ("una.toml",)]
    reads += list(singles.values())
    content = tree.read_many(reads)
    found = {}
    for d, files in members.items():
        def text(name):
            data = content.get(prefix + d + "/" + name)
            return None if data is None else data.decode("utf-8", "replace")
        edition = manifest_edition(text("una.toml") or "", text("ita.una") if "ita.una" in files else None, d)
        kept, outputs = (), ()
        for name in sorted(files):
            if name.endswith(".una") and name != "ita.una":
                k, o = directives(content[prefix + d + "/" + name], d + "/" + name)
                kept += tuple(f"{name}: {x}" for x in k)
                outputs += o
        found[d] = Case(d, edition, tuple(sorted(files.items())), (tuple(sorted(kept)), outputs))
    for r, p in singles.items():
        found[r] = Case(r, loose, (("", tree.blobs[p]),), directives(content[p], r))
    if not found:
        raise Unreadable(f"{tree.rev}: no conformance case")
    return found


def file_path(case, name):
    return CONFORMANCE + "/" + case.path + ("/" + name if name else "")


def source(data):
    """A `.una` file as the B2 comparison reads it: every line but those that are only an
    ordinary comment (the directive block included; a doc comment `---` stays)."""
    lines = []
    for raw in data.split(b"\n"):
        line = raw.rstrip(b"\r")
        stripped = line.lstrip(b" \t")
        if stripped.startswith(b"--") and not stripped.startswith(b"---"):
            continue
        lines.append(line)
    return lines


def source_edited(base, cand, was, now):
    """Whether a case's files differ beyond ordinary comments (B2). Equal blobs are equal, so
    only the files whose blob differs are read: O(changed bytes)."""
    old, new = dict(was.files), dict(now.files)
    if old.keys() != new.keys():
        return True
    differing = [name for name in old if old[name] != new[name]]
    if any(not (name.endswith(".una") or name == "") for name in differing):
        return True
    before = base.read_many([file_path(was, n) for n in differing])
    after = cand.read_many([file_path(now, n) for n in differing])
    return any(source(before[file_path(was, n)]) != source(after[file_path(now, n)])
               for n in differing)


def whole(node):
    """A line and every line below it, as one spec (H2 of the review of #3488: a grant and its
    limit lines are one grant; dropping or moving a limit widens it)."""
    word, children = node  # a `manifest.Line`
    return word + ("" if not children else " { " + "; ".join(sorted(whole(c) for c in children)) + " }")


def capabilities(text):
    """The items of a `may` line, split at the commas outside brackets."""
    items, depth, item = [], 0, ""
    for ch in text:
        depth += (ch == "[") - (ch == "]")
        if ch == "," and depth == 0:
            items.append(item.strip())
            item = ""
        else:
            item += ch
    return items + [item.strip()] if item.strip() else items


def manifest_grants(ita, toml):
    """The authority and the trust that a package manifest declares (ADR 0121 amendment of
    2026-12-22, item 3; #3478), each as one spec, so that a spec of the candidate that the base
    has not is gained. Both forms, `ita.una` and `una.toml`, give the same spec for the same thing:
      - each grant of `run`'s `grants`, with its limit or item lines (`whole`), as it is, so that
        a `grant:` directive of the same grant is the same spec; `grants` with words after it
        (`grants none`) after `run: `;
      - each capability of a `may` line of `needs`, `trust` or `boundaries`, after the section
        and the first word of the line above it (the package or the module), a ceiling the
        package grants (spec/30 §3 rule 1, ADR 0093);
      - each module of a `trust` line and of `trusted`;
      - each line of `escapes`, `sources` and `replace`: the unchecked escapes allowed, and where
        dependencies come from;
      - each line, key or value that is no form of `spec/30 §2` or `spec/13 §7` known here, after
        `unknown: ` (fail closed); a file that does not read (`manifest.py`) gives its whole text.
    The other known lines give no authority and no trust, and are not compared."""
    if ita is not None:
        try:
            return ita_grants(manifest_reader.lines(ita), manifest_reader.sections(ita))
        except manifest_reader.Unread:
            return {"ita.una: " + ita}
    if toml is not None:
        try:
            return toml_grants(tomllib.loads(toml))
        except tomllib.TOMLDecodeError:
            return {"una.toml: " + toml}
    return set()


# The lines of `ita.una` that give no authority and no trust, whole, with no line below them.
CAPABILITY = r"(?:[a-z]\w*\.)*[A-Z]\w*\[[^\[\]]+\]"
MAY = re.compile(rf"may {CAPABILITY}(?:, ?{CAPABILITY})*")
MODULE = re.compile(r"[a-z]\w*(?:\.[a-z]\w*)*")
HEAD_LINE = re.compile(r'(?:version|edition) \S+|profile (?:app|systems)|(?:about|license|home) ".*"|publish to \w+')
NEED = re.compile(r'[a-z]\w*(?:/[a-z]\w*)?(?: [0-9]\S*)?(?: as \w+)?(?: from (?:path ".*"|workspace|\w+))?')
TRUST = re.compile(r"(\S+)(?: [0-9]\S*)?(?: from \w+)? modules (.+)")
PLAIN = {"labels": re.compile(r"[A-Z]\w*"), "contracts": MODULE, "drive": re.compile(r"module \S+|(?:ticks|budget) [0-9]+"),
         "serve": re.compile(r"module \S+|within [0-9]+"), "run": re.compile(r"entry \S+|max_memory [0-9]+")}
NEED_LINE = re.compile(r"avoid \S+|accept name")


def ita_grants(top, sections):
    """The specs of `manifest_grants` for an `ita.una`, given its top lines and its sections."""
    found = {f"unknown: {whole(c)}" for c in top[0].children if c.children or not HEAD_LINE.fullmatch(c.text)}
    for section, lines in sections.items():
        for line in lines:
            word, children = line
            owner = word.split(" ", 1)[0]
            if section == "run" and owner == "grants":
                found |= {f"run: {word}"} if word != "grants" else set()
                found |= {whole(c) for c in children}
            elif section in ("needs", "trust", "boundaries"):
                form = {"needs": NEED, "trust": TRUST, "boundaries": MODULE}[section].fullmatch(word)
                if not form:
                    found.add(f"unknown: {section}: {word}")
                elif section == "trust":
                    found |= {f"trust {owner}: module {m}" for m in capabilities(form[2])}
                for child in children:
                    if MAY.fullmatch(child.text) and not child.children:
                        found |= {f"{section} {owner}: may {c}" for c in capabilities(child.text[4:])}
                    elif section != "needs" or child.children or not NEED_LINE.fullmatch(child.text):
                        found.add(f"unknown: {section} {owner}: {whole(child)}")
            elif section in ("trusted", "escapes", "sources", "replace"):
                found.add(f"{section}: {whole(line)}")
            elif not PLAIN[section].fullmatch(word) or (children and section != "contracts"):
                found.add(f"unknown: {section}: {whole(line)}")
    return found


def toml_grants(doc):
    """The specs of `manifest_grants` for a `una.toml` that is read."""
    found = set()

    def table(name, *keys):
        """The table's known keys; what is unknown, or no table, is a spec."""
        value = doc.get(name, {})
        if not isinstance(value, dict):
            found.add(f"unknown: {name} = {value!r}")
            return {}
        found.update(f"unknown: {name}.{k} = {v!r}" for k, v in value.items() if keys and k not in keys)
        return value

    def texts(name, value):
        """The items of an array of texts; anything else is a spec."""
        if isinstance(value, list) and all(isinstance(x, str) for x in value):
            return value
        found.add(f"unknown: {name} = {value!r}")
        return []
    found |= {f"unknown: {k} = {v!r}" for k, v in doc.items() if k not in
              ("package", "labels", "trusted", "escape_budget", "run", "contracts", "boundaries")}
    table("package", "name", "version", "edition", "profile")
    table("labels", "categories")
    found |= set(texts("run.grants", table("run", "entry", "max_memory", "grants").get("grants", [])))
    found |= {f"trusted: {m}" for m in texts("trusted.modules", table("trusted", "modules").get("modules", []))}
    found |= {f"escapes: checked per module {n}" for k, n in table("escape_budget", "checked_per_module").items()
              if k == "checked_per_module"}
    for module, ceiling in table("boundaries").items():
        found |= {f"boundaries {module}: may {c}" for c in texts(f"boundaries.{module}", ceiling)}
    for function, clauses in table("contracts").items():
        texts(f"contracts.{function}", clauses)
    return found


def manifest_limits(ita, toml):
    """What a manifest holds its package to: each module of `boundaries`, and each clause of
    `contracts`. One that the base has and the candidate has not is authority gained."""
    try:
        if ita is not None:
            sections = manifest_reader.sections(ita)
            return ({f"boundaries {word}" for word, _ in sections.get("boundaries", ())}
                    | {f"contracts {word}: {whole(c)}" for word, clauses in sections.get("contracts", ()) for c in clauses})
        doc = tomllib.loads(toml or "")
        tables = [doc.get(name) if isinstance(doc.get(name), dict) else {} for name in ("boundaries", "contracts")]
        return ({f"boundaries {module}" for module in tables[0]}
                | {f"contracts {name}: {c}" for name, clauses in tables[1].items() if isinstance(clauses, list) for c in clauses})
    except (manifest_reader.Unread, tomllib.TOMLDecodeError):
        return set()


def files_grants(files, read=manifest_grants):
    """The specs of every manifest of a program, given its files by path: its own, and, after
    their directory, those of the packages inside it (a path dependency)."""
    found = set()
    for path, data in files.items():
        where, _, name = path.rpartition("/")
        if name in ("ita.una", "una.toml"):
            text = data.decode("utf-8", "backslashreplace")
            specs = read(text if name == "ita.una" else None, text if name == "una.toml" else None)
            found |= {f"{where}: {s}" for s in specs} if where else specs
    return found


def case_grants(tree, case, read=manifest_grants):
    """The grant specs of a conformance case: those of its `grant:` directives and of its
    manifests."""
    found = {m.group(1) for line in case.expect[0] for m in [GRANT_LINE.fullmatch(line)] if m and read is manifest_grants}
    return found | files_grants({name: tree.read(file_path(case, name)) for name, _ in case.files
                                 if name.rpartition("/")[2] in ("ita.una", "una.toml")}, read)


def program_grants(tree, table, path, conformance, generated, read=manifest_grants):
    """The grant specs of a program of stage 2 at one revision, by its entry path, or None when
    the revision does not have it: a conformance case's, those of a program of the hunt's slice,
    whose files at this revision `generated` holds, or a package's of the repository."""
    if path in table:
        return case_grants(tree, table[path], read)
    if conformance:
        return None
    if path in generated:
        return files_grants(generated[path], read)
    files = {p[len(path) + 1:]: p for p in tree.blobs if p.startswith(path + "/")}
    if "ita.una" not in files and "una.toml" not in files:
        return None
    return files_grants({name: tree.read(p) for name, p in files.items()
                         if name.rpartition("/")[2] in ("ita.una", "una.toml")}, read)


def ledger(tree):
    text = tree.text(LEDGER)
    unsettled = set(re.findall(r'Unsettled\s*\{\s*name:\s*"([^"]*)"', text))
    names = set(re.findall(r'^\s*name:\s*"([^"]*)",\s*$', text, re.MULTILINE)) - unsettled
    return names, unsettled


def window_changelog(base, cand):
    """The rule 6 entries of the window: the candidate's CHANGELOG.md lines that BASE does not
    have, and the candidate's changelog fragments."""
    old = set(base.text("CHANGELOG.md").splitlines())
    lines = [line for line in cand.text("CHANGELOG.md").splitlines() if line not in old]
    for path in sorted(p for p in cand.blobs if p.startswith("changelog.d/") and p.endswith(".md")):
        lines += cand.text(path).splitlines()
    return lines


def no_result_changes(detail):
    """Why a `conformance-fix` of edition 0.3 changes a result, or None (ADR 0121, amendment of
    2026-12-26, item 3): both releases accept the program, and only the report or the Core export differs."""
    if check_codes(detail, "base") or check_codes(detail, "candidate"):
        return "edition 0.3 admits a conformance fix only where both releases accept the program"
    a, b = detail["base"], detail["candidate"]
    changed = [c for c in a if c not in ("report", "core") and a[c] != b[c]]
    if changed:
        return f"edition 0.3 admits a conformance fix only where no result changes: `una {changed[0]}` differs"
    return None


def justifications(tree, where):
    text = tree.text(CHANGES, required=False)
    if text is None:
        return []
    try:
        doc = tomllib.loads(text)
    except tomllib.TOMLDecodeError as error:
        raise Unreadable(f"{where}: {CHANGES}: {error}") from None
    if doc.get("schema") != SCHEMA or set(doc) - {"schema", "change"}:
        raise Unreadable(f"{where}: {CHANGES}: schema is not {SCHEMA}, or an unknown key")
    entries = doc.get("change", [])
    if not isinstance(entries, list):
        raise Unreadable(f"{where}: {CHANGES}: `change` is not an array of tables")
    out = []
    for i, entry in enumerate(entries):
        # A `solver` entry, and no other, is for every case and every stable edition, and an entry of
        # `library.py`, and no other, for every case of its edition.
        every = isinstance(entry, dict) and (entry.get("case"), entry.get("edition")) == (stable.EVERY,) * 2
        added = isinstance(entry, dict) and entry.get("kind") == library.KIND
        if (not isinstance(entry, dict)
                or set(entry) - extra_fields(entry) != {"case", "edition", "kind", "ref", "issue"}
                or not all(isinstance(entry[k], str) for k in ("case", "edition", "kind", "ref"))
                or not isinstance(entry["issue"], int) or isinstance(entry["issue"], bool)
                or entry["issue"] <= 0 or entry["kind"] not in KINDS + stable.KINDS
                or every != (entry["kind"] == "solver") or (entry["case"] == stable.EVERY) != (every or added)
                or (added and "functions" not in extra_fields(entry)) or not (every or EDITION.fullmatch(entry["edition"]))):
            raise Unreadable(f"{where}: {CHANGES}: change {i + 1} is not "
                             "{case, edition, kind (" + ", ".join(dict.fromkeys(KINDS + stable.KINDS)) + "), ref, issue > 0}")
        out.append(tuple(sorted((k, tuple(v) if isinstance(v, list) else v) for k, v in entry.items())))
    return out


def error_codes(expect):
    return collections.Counter(m.group(1) for line in expect[0]
                               for m in [ERROR.search(line)] if m)


def refused(expect):
    """Whether a case's expectations refuse the program: an error that `una check` reports, an
    `error` line that does not read as one included. A
    run-time fault (U6xxx, a run of a program the check accepts) is no refusal, as at stage 2,
    which reads `una check` alone (M2 of the review of #3488: a crash fix is a conformance fix)."""
    return any("expect: error" in line and not (ERROR.search(line) and ERROR.search(line).group(1).startswith("U6"))
               for line in expect[0])


def non_outcome(expect):
    return tuple(line for line in expect[0]
                 if not ERROR.search(line) and not any(f"expect: {o}" in line for o in OUTCOMES))


def previous_release(repo, candidate):
    """The newest release tag vX.Y.Z (no pre-release suffix) that is an ancestor of the
    candidate and not on the candidate itself."""
    tags = git(repo, "tag", "--merged", candidate, "--list", "v*").decode().split()
    own = set(git(repo, "tag", "--points-at", candidate).decode().split())
    best = None
    for tag in tags:
        m = RELEASE_TAG.fullmatch(tag)
        if m and tag not in own:
            key = tuple(int(x) for x in m.groups())
            if best is None or key > best[0]:
                best = (key, tag)
    if best is None:
        raise Unreadable(f"no release tag vX.Y.Z is an ancestor of {candidate}")
    return best[1]


def compare(repo, base_rev, cand_rev, binaries=None, jobs=2, volatile=None, hunt=hunt_slice.programs,
            override=False, tests=None, served=servers.SERVERS):
    """Returns (log lines, failures, incomplete). With `binaries`, a pair of paths (the previous
    release's `una` and the candidate's), stage 2 runs too; `hunt` makes the hunt's fixed
    slice (`hunt_slice.programs`), and `override` says that the previous `una` is not the digest-checked
    archive of the base tag. `tests` are the two test builds that run the example servers, and
    `served` the servers: `servers.SERVERS`, but for a self-test whose repository has none."""
    base, cand = Tree(repo, base_rev), Tree(repo, cand_rev)
    log = [f"preview gate: base {base_rev} ({base.commit}), candidate {cand.commit}"]
    judge = stable.Judge(sys.modules[__name__], base, cand)
    scope = judge.scope
    log.append("editions compared: " + ", ".join(sorted(scope)))
    if judge.any:
        log.append("modes: " + ", ".join(f"{e}: {judge.mode(e)}" for e in sorted(scope)))
    # A preview edition is one that both the specification and the code mark, at both revisions.
    previews = set.intersection(*(preview_editions(t) & marked_previews(t) for t in (base, cand)))
    started = time.monotonic()
    for tree in (base, cand):
        for path in tree.odd:
            if path.startswith((CONFORMANCE + "/", hunt_slice.GENERATORS + "/")
                               + tuple(prefix + "/" for _, prefix, _ in differential.PACKAGE_SOURCES)):
                raise Unreadable(f"{tree.rev}: {path} is not a regular file, which the gate does not compare")
    old, new = cases(base), cases(cand)
    names, unsettled = ledger(cand)
    _, base_unsettled = ledger(base)
    changelog = window_changelog(base, cand)
    entries = set(justifications(cand, "candidate")) - set(justifications(base, "base"))
    by_files = collections.defaultdict(list)
    for case in new.values():
        if case.path not in old:
            by_files[(case.edition, case.files)].append(case.path)
    changes, renamed, unchanged, failures, incomplete = {}, [], 0, [], []
    counts = collections.Counter(c.edition for c in old.values() if c.edition in scope)
    for path, case in sorted(old.items()):
        if case.edition not in scope:
            continue
        now = new.get(path)
        if now is not None and now.edition == case.edition:
            if now.expect != case.expect:
                changes[(path, case.edition)] = ("changed", case, now)
            elif source_edited(base, cand, case, now):
                changes[(path, case.edition)] = ("source edited", case, now)
            else:
                unchanged += 1
        elif now is not None:
            changes[(path, case.edition)] = (f"moved to edition {now.edition}", case, None)
        else:
            targets = by_files.get((case.edition, case.files), [])
            if len(targets) == 1:
                renamed.append(f"{path} -> {targets[0]}")
                by_files[(case.edition, case.files)] = []
            else:
                changes[(path, case.edition)] = ("deleted", case, None)
    log.append("stage 1, expectations: cases at base: "
               + (", ".join(f"{e}: {n}" for e, n in sorted(counts.items())) or "none")
               + f"; unchanged {unchanged}, renamed with identical files {len(renamed)}, "
               f"changed {len(changes)}; {time.monotonic() - started:.1f} s")
    log += [f"  renamed: {r}" for r in renamed]
    differences, slice_programs, contents = {}, [], {}
    stopped = set()  # the cases of `previous` that are INCOMPLETE, so their entries name no difference
    previous = {(e["case"], e["edition"]): e for e in map(dict, entries) if previous_error.FIELD in e}
    # The entries of `library.py`: only one that holds by itself takes anything out of an export.
    grown, functions, taken = collections.defaultdict(list), {}, {}
    for e in sorted((dict(entry) for entry in entries if dict(entry)["kind"] == library.KIND), key=str):
        grown[e["edition"]].append(e)
    for edition, some in sorted(grown.items()):
        problem = ("two entries: one covers the edition" if len(some) > 1 else terms(some[0], edition, changelog, previews)
                   or spec_rule(cand, some[0]["ref"]) or library.problem_of(sys.modules[__name__], cand, some[0], edition))
        if problem:
            failures.append(f"{library.KIND} (edition {edition}, #{some[0]['issue']}): {problem}")
        else:
            functions[edition] = some[0]["functions"]
    versions = {(CONFORMANCE + "/" + e["case"], e["edition"]): {} for e in map(dict, entries) if e["kind"] == encoding.KIND}
    if binaries is not None:
        started = time.monotonic()
        compared = scope & served_editions(binaries[0])
        log += [f"stage 2 leaves out edition {e}: the previous release's `una` does not serve it"
                for e in sorted(scope - compared)]
        try:
            slice_programs, contents, lacks = hunt(base, cand, compared, log, differential.Program)
            found, unsure, sizes = differential.run_differential(
                base, cand, compared, cases, manifest_edition, binaries[0], binaries[1], jobs, log,
                extra=(slice_programs, contents), previous=previous, functions=functions, versions=versions, taken=taken,
                **({"volatile": volatile} if volatile else {}))
        except (differential.VolatileError, manifest_reader.Unread) as error:
            raise Unreadable(str(error)) from None
        more, missing_runs, _ = servers.compare(differential, base, cand, manifest_edition, tests,
                                                volatile or differential.VOLATILE, log, served)
        found, hidden = judge.settle(found + more, log)
        unsure = unsure + missing_runs + hidden
        for program, detail in found:
            differences.setdefault((entry_path(program), program.edition), []).append((program, detail))
        incomplete = [f"{p.path} ({p.revision}, edition {p.edition}): {d}" for p, d in unsure]
        stopped = {(entry_path(p), p.edition) for p, _ in unsure if p.previous is not None}
        per_edition = collections.Counter(p.edition for p, _ in found)
        # A program that an entry of `library.py` covers is a difference too.
        for e, some in taken.items():
            per_edition[e] += sum(n for (alone, _), n in some.items() if alone)
        halted = {(p.path, p.edition) for p, _ in unsure}
        log.append("stage 2, differential: differences per edition: "
                   + ", ".join(f"{e}: {per_edition.get(e, 0)} of {n}" for e, n in sorted(sizes.items()))
                   + f"; incomplete {len(incomplete)}; {time.monotonic() - started:.1f} s")
        incomplete += [f"the corpus lacks {part}" for part in lacks]
        if override:
            why = check_override(repo, base_rev, base.commit, binaries[0])
            if why:
                incomplete.append(f"unchecked: the previous release's una {binaries[0]} is not its "
                                  f"digest-checked archive, and {why}")
            else:
                log.append(f"previous una: {binaries[0]} reports {base_rev}'s version and is tied to it")
    used, solver = {}, None
    for entry in sorted(entries):
        e = dict(entry)
        key = (e["case"], e["edition"])
        if e["kind"] == "solver":
            if solver is not None:
                failures.append("two `solver` entries: one covers the window (ADR 0144 rule 19)")
            solver = e
        elif e["kind"] == library.KIND:
            continue  # below, with what it took out
        elif e["kind"] == encoding.KIND and key[0] in new and key not in used:
            used[key] = e  # judged at both versions of the case, which may each differ or not
        elif key not in changes and key not in differences and key not in stopped:
            failures.append(f"{e['case']} (edition {e['edition']}): a justification added since "
                            f"{base_rev} names no change of this case")
        elif key in used:
            failures.append(f"{e['case']} (edition {e['edition']}): two justifications")
        else:
            used[key] = e
    spec_problems = {e["ref"]: spec_rule_both(base, cand, base_rev, e["ref"]) for e in used.values()
                     if e["kind"] == "conformance-fix"}

    def gained(key):
        """The grant specs that the case or program of a `conformance-fix` entry gains."""
        if used.get(key, {}).get("kind") != "conformance-fix":
            return set()
        conformance = key[0] in old or key[0] in new
        (before, had), (after, has) = ([program_grants(tree, table, key[0], conformance, {
            p.path: {name: contents[blob] for name, blob in p.files}
            for p in slice_programs if p.path == key[0] and p.revision in (revision, "both")}, read)
            for read in (manifest_grants, manifest_limits)]
            for tree, table, revision in ((base, old, "base"), (cand, new, "candidate")))
        # A program the base has not (a new or renamed one) gains every grant it has (H1 of the
        # review of #3488). One the candidate has not gains what nobody can read: unknown (H2 of
        # the review of #2888).
        return None if after is None else after - (before or set()) | {f"no more {x}" for x in (had or set()) - has}

    def mixed(edition, sides):
        """The log's note on an item of a preview edition that holds a package of a stable edition."""
        held = judge.holds(edition, sides)
        return [f"for review: it holds a package of the stable edition {', '.join(held)}, and its entry, of a preview "
                "edition, has no evidence of ADR 0144 rule 19"] if held else []

    def read_program(program):
        tree = base if program.revision == "base" else cand
        blobs = dict(program.files)
        return blobs, lambda name: (contents[blobs[name]] if blobs[name] in contents
                                    else tree.read(f"{program.path}/{name}"))
    for key, e in sorted(used.items()):
        if e["kind"] != encoding.KIND:
            continue
        # Each version of the case is refused by the other release: the two are judged together, here alone.
        path, edition = key
        where = (f"{CONFORMANCE}/{path}", edition)
        change = changes.pop(key, None)
        differences.pop(key, None)
        run = None if binaries is None or where in halted else versions[where]
        problem, notes, form = terms(e, edition, changelog, previews), [], ()
        if problem is None:
            problem, notes, form = encoding.judge(sys.modules[__name__], Context(e, edition, path, base, cand, base_rev, old, new),
                                                  change, run, functions.get(edition, ()))
        if binaries is not None and where in halted and change is None:
            continue  # INCOMPLETE, and named there
        if form:  # its form is judged with the others; stage 2 counted the program
            taken.setdefault(edition, collections.Counter())[(False, form)] += 0
        head = f"{path} (edition {edition}, {change[0] if change else 'new'})"
        if problem:
            failures.append(f"{head}: {e['kind']} {e['ref']!r} (#{e['issue']}): {problem}")
        else:
            notes += mixed(edition, [(dict(c.files), lambda name, t=t, c=c: t.read(file_path(c, name)))
                                     for t, c in ((base, change and change[1]), (cand, new.get(path))) if c is not None])
            log += [f"  {head}: {note}" for note in notes]
            log.append(f"  justified: {head}: {e['kind']} {e['ref']!r} (#{e['issue']})")
    for edition in sorted(functions):
        e = grown[edition][0]
        problem, notes = library.judge(e, edition, taken.get(edition, collections.Counter()))
        if problem:
            failures.append(f"{library.KIND} (edition {edition}, #{e['issue']}): {problem}")
        log += [f"  {note}" for note in notes]
        if not problem:
            log.append(f"  justified: {library.KIND} (edition {edition}): {e['ref']!r} (#{e['issue']})")
    if solver is not None:
        problem = judge.solver(solver, used, changes, differences, contents, log)
        if problem:
            failures.append(f"solver {solver['ref']!r} (#{solver['issue']}): {problem}")
    for key, (what, was, now) in sorted(changes.items()):
        path, edition = key
        e = used.get(key)
        head = f"{path} (edition {edition}, {what})"
        if e is None:
            failures.append(f"{head}: no justification in {CHANGES} added since {base_rev}")
            continue
        notes = []
        if judge.mode(edition) != "preview":
            problem = judge.change(e, edition, was, now, spec_problems, gained(key))
        elif stable.preview_problem(e, edition):
            problem = stable.preview_problem(e, edition)
        elif e["kind"] in CHECKS:
            problem, notes = terms(e, edition, changelog, previews), []
            if problem is None:
                problem, notes = CHECKS[e["kind"]].change(
                    sys.modules[__name__], Context(e, edition, path, base, cand, base_rev, old, new), was, now)
        else:
            problem = check(e, edition, was, now, names, unsettled, base_unsettled, changelog, spec_problems,
                            gained(key))
        if not problem:
            notes = notes + mixed(edition, [(dict(c.files), lambda name, t=t, c=c: t.read(file_path(c, name)))
                                            for t, c in ((base, was), (cand, now)) if c is not None])
        log += [f"  {head}: {note}" for note in notes]
        if problem:
            failures.append(f"{head}: {e['kind']} {e['ref']!r} (#{e['issue']}): {problem}")
        else:
            log.append(f"  justified: {head}: {e['kind']} {e['ref']!r} (#{e['issue']})")
    for key, found in sorted(differences.items()):
        path, edition = key
        e = used.get(key)
        for program, detail in found:
            head = (f"{program.path} ({program.revision}, edition {edition}): `una {detail['command']}` "
                    f"differs at {detail['at']}")
            if e is None:
                failures.append(f"{head}: no justification in {CHANGES} added since {base_rev}")
                failures.append("  " + excerpt(detail))
                continue
            notes = []
            if judge.mode(edition) != "preview":
                problem, notes = judge.difference(e, edition, detail, spec_problems, gained(key))
            elif stable.preview_problem(e, edition):
                problem = stable.preview_problem(e, edition)
            elif e["kind"] in CHECKS:
                problem, notes = terms(e, edition, changelog, previews), []
                if problem is None:
                    problem, notes = CHECKS[e["kind"]].difference(
                        sys.modules[__name__], Context(e, edition, path, base, cand, base_rev, old, new), program, detail)
            else:
                problem = check_difference(e, edition, detail, names, unsettled, base_unsettled, changelog,
                                           spec_problems, gained(key))
            if previous_error.FIELD in e and program.previous is None:
                problem = "it names an internal error of the previous release on no new case"
            elif program.previous is not None:
                if edition not in previews:
                    problem = f"edition {edition} is no preview, and only a preview has this exception"
                log.append(previous_error.named(program.path, program.previous))
            if not problem:
                notes = notes + mixed(edition, [read_program(program)])
            log += [f"  {program.path}: {note}" for note in notes]
            if problem:
                failures.append(f"{head}: {e['kind']} {e['ref']!r} (#{e['issue']}): {problem}")
            else:
                log.append(f"  justified: {head}: {e['kind']} {e['ref']!r} (#{e['issue']})")
    return log, failures, incomplete


def entry_path(program):
    """The `case` of a justification that names a program of stage 2."""
    prefix = CONFORMANCE + "/"
    return program.path[len(prefix):] if program.path.startswith(prefix) else program.path


def excerpt(detail, limit=600):
    """The two sides of a difference at its first differing command, cut short for the log."""
    command = detail["command"]
    a = json.dumps(detail["base"][command], sort_keys=False)
    b = json.dumps(detail["candidate"][command], sort_keys=False)
    at = 0
    while at < min(len(a), len(b)) and a[at] == b[at]:
        at += 1
    start = max(0, at - 120)
    return (f"previous: ...{a[start:start + limit // 2]}... | "
            f"candidate: ...{b[start:start + limit // 2]}...")


def check_codes(detail, side):
    """The error codes of `una check` on the program, warnings left out (rule 5)."""
    return collections.Counter(detail["errors"][side])


def check_difference(e, edition, detail, names, unsettled, base_unsettled, changelog, spec_problems,
                     gained=frozenset()):
    """Whether a justification holds for a difference of stage 2."""
    kind = e["kind"]
    allowed = NARROW_EDITIONS.get(edition, KINDS)
    if kind not in allowed:
        return f"edition {edition} allows only {', '.join(allowed)} (ADR 0121 rule 13)"
    if kind == "reformat":
        return "a reformat changes the source alone, never what a binary does with it"
    if kind == "conformance-fix" and spec_problems.get(e["ref"]):
        return spec_problems[e["ref"]]
    problem = rule6(e, edition, changelog)
    if problem or kind == "fix":
        return problem
    if kind == "conformance-fix":
        problem = no_result_changes(detail) if edition in NARROW_EDITIONS else None
        if problem:
            return problem
        loosens = bool(check_codes(detail, "base")) and not check_codes(detail, "candidate")
        return bound(loosens, gained, rule6_lines(e, edition, changelog))
    if kind == "u7007":
        if e["ref"] not in names:
            return "not a construct of the ledger"
        if "U7007" not in check_codes(detail, "candidate"):
            return "the candidate's `una check` does not report U7007 on it"
        return None
    if kind == "unsettled":
        if e["ref"] not in unsettled:
            return "not an unsettled point of the candidate's ledger"
        if e["ref"] not in base_unsettled:
            return "not an unsettled point at the base: a point is declared only when its construct lands (rule 5)"
        return None
    before, after = check_codes(detail, "base"), check_codes(detail, "candidate")
    if not after or before - after or sum(after.values()) <= sum(before.values()):
        return (f"not stricter: `una check` reports {sorted(before.elements())} with the previous "
                f"binary and {sorted(after.elements())} with the candidate's")
    return None


def check(e, edition, was, now, names, unsettled, base_unsettled, changelog, spec_problems,
          gained=frozenset()):
    kind, ref = e["kind"], e["ref"]
    allowed = NARROW_EDITIONS.get(edition, KINDS)
    if kind not in allowed:
        return f"edition {edition} allows only {', '.join(allowed)} (ADR 0121 rule 13)"
    if kind == "conformance-fix" and spec_problems.get(ref):
        return spec_problems[ref]
    problem = rule6(e, edition, changelog)
    if problem or kind == "fix":
        return problem
    if kind == "conformance-fix":
        if now is None:
            # H1 of the review of #3488: its new copy, at another path or edition, is never
            # compared, so the bound cannot be checked.
            return ("a conformance fix of a deleted case, or of one moved to another edition, cannot "
                    "be held to its bound (ADR 0121 amendment of 2026-12-22, item 3)")
        if edition in NARROW_EDITIONS and was.expect != now.expect:
            return f"edition {edition} admits a conformance fix only where no result changes, and its expectations changed"
        return bound(refused(was.expect) and not refused(now.expect), gained, rule6_lines(e, edition, changelog))
    if kind == "reformat":
        if now is None:
            return "a deleted or moved case is not a reformat"
        if was.expect != now.expect:
            return "its expectations changed: a reformat changes the source alone"
        return None
    if kind == "u7007":
        if ref not in names:
            return "not a construct of the ledger"
        if now is not None and "U7007" not in error_codes(now.expect):
            return "the candidate does not expect U7007 at this case"
        return None
    if kind == "unsettled":
        if ref not in unsettled:
            return "not an unsettled point of the candidate's ledger"
        if ref not in base_unsettled:
            return "not an unsettled point at the base: a point is declared only when its construct lands (rule 5)"
        return None
    # stricter
    if now is None:
        return "a deleted or moved case cannot be shown stricter"
    before, after = error_codes(was.expect), error_codes(now.expect)
    if not after or before - after or sum(after.values()) <= sum(before.values()):
        return (f"not stricter: errors {sorted(before.elements())} at base, "
                f"{sorted(after.elements())} now; every error must stay and one be added")
    if non_outcome(was.expect) != non_outcome(now.expect):
        return "not stricter: its grants or pending line changed too"
    return None


def main(argv):
    """The gate, whose every end has a result line: one that stops by an error of its own, in its
    self-test too, says FAIL by name, which the release record quotes, never a traceback alone."""
    try:
        return run(argv)
    except Exception as error:  # not SystemExit: a usage error names itself
        traceback.print_exc()
        at = traceback.extract_tb(error.__traceback__)[-1]
        print(f"preview gate: FAIL (the gate itself failed, so it compared nothing to its end: {type(error).__name__}: "
              f"{' '.join(str(error).split())[:300]}, at {os.path.basename(at.filename)}:{at.lineno})",
              file=sys.stderr if "--print-base" in argv else sys.stdout)
        return 1


def run(argv):
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--repo", default=".")
    parser.add_argument("--base")
    parser.add_argument("--candidate", default="HEAD")
    parser.add_argument("--base-una", help="the previous release's una (stage 2)")
    parser.add_argument("--candidate-una", help="the candidate's una (stage 2)")
    parser.add_argument("--base-una-override", action="store_true",
                        help="--base-una is not the base's digest-checked archive: check that it is "
                             "tied to the tag, or the run is unchecked (never PASS)")
    parser.add_argument("--base-test-una", help="a test build of the base tag, for the example servers (servers.py)")
    parser.add_argument("--candidate-test-una", help="a test build of the candidate, for the example servers")
    parser.add_argument("--jobs", type=int, default=2, help="programs run at once in stage 2")
    parser.add_argument("--volatile", help="the volatile list (default: scripts/preview-gate/volatile.txt)")
    parser.add_argument("--expectations-only", action="store_true",
                        help="run stage 1 alone; never a PASS of the gate")
    parser.add_argument("--print-base", action="store_true",
                        help="print the previous release's tag for --candidate, and exit")
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--self-test-jobs", type=int, default=parts.jobs(),
                        help="parts of the self-test that run at once (default: 4, or half the cores)")
    parser.add_argument("--self-test-part", nargs=3, metavar=("GROUP", "SHARE", "OF"), help=argparse.SUPPRESS)
    parser.add_argument("--self-test-result", metavar="PATH", help=argparse.SUPPRESS)
    args = parser.parse_args(argv)
    if args.self_test_jobs < 1:
        parser.error("--self-test-jobs is at least 1")
    if args.self_test_part:
        group, share, of = args.self_test_part
        results = parts.Share(int(share), int(of), sys.stderr)
        GROUPS[group][1](results)
        rows = [row for _, _, some in results.found + results.strays for row in some]
        print_rows(rows)
        if args.self_test_result:  # for the whole self-test, which reads the failures there
            parts.write(args.self_test_result, results)
            return 0
        return 0 if all(ok for _, ok, _ in rows) else 1
    if args.self_test:
        return self_test(args.self_test_jobs)
    if args.print_base:
        try:
            print(previous_release(args.repo, args.candidate))
        except Unreadable as error:
            print(f"preview gate: COULD NOT COMPARE: {error}", file=sys.stderr)
            return 2
        return 0
    if args.expectations_only == bool(args.base_una and args.candidate_una) or \
            bool(args.base_una) != bool(args.candidate_una):
        parser.error("give --base-una and --candidate-una, or --expectations-only")
    binaries = None
    if not args.expectations_only:
        binaries = (os.path.abspath(args.base_una), os.path.abspath(args.candidate_una))
    if bool(args.base_test_una) != bool(args.candidate_test_una):
        parser.error("give both --base-test-una and --candidate-test-una, or neither")
    tests = (os.path.abspath(args.base_test_una), os.path.abspath(args.candidate_test_una)) if args.base_test_una else None
    started = time.monotonic()
    try:
        for una in (binaries or ()) + (tests or ()):
            if not (os.path.isfile(una) and os.access(una, os.X_OK)):
                raise Unreadable(f"{una} is not an executable file")
        base = args.base or previous_release(args.repo, args.candidate)
        if not RELEASE_TAG.fullmatch(base):
            raise Unreadable(f"the base {base} is not a release tag vX.Y.Z")
        base_commit = git(args.repo, "rev-parse", "--verify", f"refs/tags/{base}^{{commit}}").decode().strip()
        cand_commit = git(args.repo, "rev-parse", "--verify", args.candidate + "^{commit}").decode().strip()
        if subprocess.run(["git", "-C", args.repo, "merge-base", "--is-ancestor",
                           base_commit, cand_commit]).returncode != 0:
            raise Unreadable(f"{base} is not an ancestor of {cand_commit}")
        log, failures, incomplete = compare(args.repo, base, cand_commit, binaries, args.jobs,
                                            args.volatile, override=args.base_una_override, tests=tests)
    except Unreadable as error:
        print(f"preview gate: COULD NOT COMPARE: {error}")
        return 2
    print("\n".join(log))
    for failure in failures:
        print(f"preview gate: FAIL: {failure}")
    for item in incomplete:
        print(f"preview gate: INCOMPLETE: {item}")
    elapsed = f"{time.monotonic() - started:.1f} s"
    if failures:
        print(f"preview gate: FAIL ({len(failures)} unjustified; {elapsed})")
        return 1
    if incomplete:
        named = [i for i in incomplete if i.startswith(("the corpus lacks ", "unchecked: "))]
        print(f"preview gate: INCOMPLETE ({len(incomplete) - len(named)} programs"
              + "".join(f"; {'the previous una is unchecked' if i.startswith('unchecked') else i}" for i in named)
              + f"; {elapsed})")
        return 3
    if binaries is None:
        print(f"preview gate: stage 1 PASS; stage 2 did not run, so this is not a PASS of the gate ({elapsed})")
        return 0
    print(f"preview gate: PASS ({servers.SUMMARY}{previous_error.summary(log)}{library.summary(log)}; {elapsed})")
    return 0


# --- self-test: the conformance of ADR 0121 rule 12, on a repository made for it -----------------

def refusal_test():
    """An `error` expectation that does not read still refuses the program; a run-time fault does not."""
    return ("bound: a refused case whose `error` line does not read is still refused",
            refused((("expect: error U2001",), ())) and not refused((("expect: error U6003 at m.una:1:1",), ())), [])


def failure_test():
    """An error of the gate itself, in a comparison or in the self-test, ends in a line that names it."""
    def broken(*_args, **_kwargs):
        raise KeyError("a fault")
    ends = []
    for name, argv in (("previous_release", ["--expectations-only"]), ("self_test", ["--self-test"])):
        saved, out = globals()[name], io.StringIO()
        globals()[name] = broken
        try:
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(io.StringIO()):
                ends.append((main(argv), out.getvalue()))
        finally:
            globals()[name] = saved
    return ("an error of the gate itself is a FAIL that names it, in its self-test too",
            all(code == 1 and "preview gate: FAIL (the gate itself failed" in text and "KeyError: 'a fault'" in text
                for code, text in ends), ends)


def grants_test(f):
    """The grant count of a conformance fix, on the repository of fixture.py: each thing that a
    manifest of the tag gains fails, in both forms, and a change that gives nothing passes."""
    def changed(name, old, new, directive=""):
        def edits():
            path = f"{CONFORMANCE}/types/{name}/" + ("ita.una" if name == "m" else "una.toml")
            text = f.ITA if name == "m" else f.TOML
            assert text.count(old) == 1, old
            f.write(path, text.replace(old, new))
            if directive:
                f.write(f"{CONFORMANCE}/types/{name}/src/main.una", f"-- spec: spec/29 §5\n-- expect: ok\n{directive}-- key: {name}\nmodule m\n")
            f.entry(f"types/{name}", "0.5" if name == "m" else "0.3", kind="conformance-fix", ref="spec/29 §5 rule 1",
                    line="conformance fix, `spec/29 §5 rule 1`")
        return edits
    vendor, lock = "  vendor\n    may Console[print]\n", "  m.f\n    @console: Console[print]\n"
    for name, what, old, new, *directive in (
            ("m", "a raised `may` ceiling of a boundary", vendor, vendor.replace("print]", "print], Clock[now]")),
            ("m", "a raised `may` ceiling of a need", "from path \"../dep\"\n    may Console[print]", "from path \"../dep\"\n    may Console[print], Clock[now]"),
            ("m", "a raised `may` ceiling of a trust line", "kit.core\n    may Console[print]", "kit.core\n    may Console[print], Clock[now]"),
            ("m", "a boundary dropped", "boundaries\n" + vendor + "\n", ""),
            ("m", "a lock dropped", "contracts\n" + lock + "\n", ""),
            ("m", "a trusted module added", "  release\n", "  release\n  more\n"),
            ("m", "a module added to a trust line", "kit.core\n", "kit.core, kit.more\n"),
            ("m", "a trust line added", "trust\n", "trust\n  own/other 1 modules other\n"),
            ("m", "a `grant:` directive added", "  Pii\n", "  Pii\n  Bank\n", "-- grant: console\n"),
            ("m", "a run grant added", "    files \"data\" read\n", "    files \"data\" read\n    clock\n"),
            ("m", "a run grant with a mode added", "\"data\" read\n", "\"data\" read, write\n"),
            ("m", "a limit line widened", "at most 5 per second", "at most 50 per second"),
            ("m", "a limit line dropped", "      at most 5 per second\n", ""),
            ("m", "the `escapes` budget raised", "checked per module 1", "checked per module 9"),
            ("m", "a source added", "sources\n", "sources\n  other \"https://b.example\"\n    root \"sha256:01\"\n"),
            ("m", "a replacement added", "replace\n", "replace\n  own/more 1.0.0 with from path \"../more\"\n"),
            ("m", "an unknown line of the head", "  edition 0.5\n", "  edition 0.5\n  colour blue\n"),
            ("m", "an unknown line of a need", "\"../dep\"\n", "\"../dep\"\n    allow all\n"),
            ("m", "an unknown line of a boundary", "  vendor\n", "  vendor\n    allow all\n"),
            ("m", "an unknown line of the contracts", "  m.f\n", "  allow all\n    x\n  m.f\n"),
            ("m", "an unknown section", "run\n", "foreign\n  c \"lib.c\"\n\nrun\n"),
            ("t", "a raised ceiling of a boundary", "vendor = [\"Console[print]\"]", "vendor = [\"Console[print]\", \"Clock[now]\"]"),
            ("t", "a boundary dropped", "vendor = [\"Console[print]\"]\n", ""),
            ("t", "a lock dropped", "\"m.f\" = [\"@console: Console[print]\"]\n", ""),
            ("t", "a trusted module added", "[\"release\"]", "[\"release\", \"more\"]"),
            ("t", "a run grant added", ":get\"]", ":get\", \"clock\"]"),
            ("t", "a method added to a run grant", ":get\"]", ":get,post\"]"),
            ("t", "the escape budget raised", "per_module = 1", "per_module = 9"),
            ("t", "an unknown key of a table", "[run]\n", "[run]\nallow = \"all\"\n"),
            ("t", "an unknown key of the package", "[package]\n", "[package]\nlicense = \"MIT\"\n"),
            ("t", "an unknown table", "[run]\n", "[sources]\nx = \"y\"\n\n[run]\n"),
            ("t", "grants that are no array of texts", "grants = [\"http:https://a.example:get\"]", "grants = \"all\"")):
        f.scenario(f"grant count: {'ita.una' if name == 'm' else 'una.toml'}: {what} fails", "FAIL", {},
                   changed(name, old, new, *directive), "which widens authority")
    for name, what, old, new in (
            ("m", "another version", "  version 0.1.0\n", "  version 0.2.0\n"),
            ("m", "another label", "  Pii\n", "  Pii\n  Bank\n"), ("m", "a ceiling lowered to none", "  vendor\n    may Console[print]\n", "  vendor\n"),
            ("t", "another name and version", "\"t\"\nversion = \"0.1.0\"", "\"u\"\nversion = \"0.2.0\""),
            ("t", "another label", "\"Pii\"", "\"Pii\", \"Bank\""), ("t", "a grant dropped", "[\"http:https://a.example:get\"]", "[]")):
        f.scenario(f"grant count: {'ita.una' if name == 'm' else 'una.toml'}: {what} passes", "PASS", {}, changed(name, old, new))


def gate_test(results):
    """The tests of both stages, with the kinds of justification that this file checks."""
    env = dict(os.environ, GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1",
               GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@example.invalid",
               GIT_COMMITTER_NAME="t", GIT_COMMITTER_EMAIL="t@example.invalid")

    with tempfile.TemporaryDirectory(prefix="preview-gate-") as tmp:
        def sh(*args):
            subprocess.run(["git", "-C", tmp, *args], check=True, env=env, capture_output=True)

        def write(path, text):
            full = os.path.join(tmp, path)
            os.makedirs(os.path.dirname(full), exist_ok=True)
            with open(full, "w", encoding="utf-8") as f:
                f.write(text)

        def remove(path):
            os.remove(os.path.join(tmp, path))

        def case(expect, body="module m\n"):
            return "".join(f"-- {line}\n" for line in
                           ["test: t", "spec: spec/13 §7", *(f"expect: {x}" for x in expect)]) + body

        def changes(*entries):
            out = f'schema = "{SCHEMA}"\n'
            for c, ed, kind, ref, issue in entries:
                out += (f'\n[[change]]\ncase = "{c}"\nedition = "{ed}"\nkind = "{kind}"\n'
                        f'ref = "{ref}"\nissue = {issue}\n')
            return out

        sh("init", "-q", "-b", "main")
        sh("config", "maintenance.auto", "false")  # a `git gc` that it starts leaves the process group
        SPEC_TEXT = ("## 7. Editions\n\n**Edition `0.3` is a preview** ...\n**Edition `0.4` is a preview** ...\n\n"
                     "1. A rule.\n2. Another rule.\n\n## 8. Next\n\n3. A rule of another section.\n")
        write(SPEC, SPEC_TEXT)
        write(SEAL, 'pub const SEAL: &str = "[package]\\nedition = \\"0.1\\"\\n";\n')
        write(LEDGER, 'const A: &[Unsettled] = &[Unsettled {\n    name: "the order",\n    reason: "r",\n}];\n'
                      'pub static LEDGER = [\n    Entry {\n        name: "for ever",\n    },\n];\n')
        write("CHANGELOG.md", "# Changelog\n\n## Unreleased\n")
        def is_preview(stable, preview):
            return ("impl Edition {\n    pub fn is_preview(self) -> bool {\n        match self {\n"
                    f"            {stable} => false,\n            {preview} => true,\n"
                    "        }\n    }\n}\n")
        write(MANIFEST, is_preview("Edition::V0_1 | Edition::V0_2",
                                   "Edition::V0_3 | Edition::V0_4 | Edition::V0_5"))
        write(CHANGES, changes())
        write(CONFORMANCE + "/types/loose.una", case(["ok"]))
        manifest = "ita c\n  version 0.1.0\n  edition 0.4\n"
        for name in ("a", "b", "c", "d", "e", "f", "g"):
            write(f"{CONFORMANCE}/types/{name}/ita.una", manifest)
            write(f"{CONFORMANCE}/types/{name}/src/main.una", case(["error U2001 at src/main.una:5:1"]))
        write(f"{CONFORMANCE}/types/h/ita.una", manifest)
        write(f"{CONFORMANCE}/types/h/src/main.una",
              case(["ok"], body="module m\n-- key: h\n").replace("-- expect: ok\n", "-- expect: ok\n-- grant: console\n"))
        write(f"{CONFORMANCE}/types/old/una.toml", '[package]\nname = "old"\nedition = "0.3"\n')
        write(f"{CONFORMANCE}/types/old/src/main.una", case(["ok"]))
        # A case whose manifest grants `console` (#3478: a `grant:` directive of a grant the
        # manifest already holds is not a gained grant).
        # Its manifest has the shapes of examples/proxy (a grant with limit lines) and a ceiling.
        granted = ("ita c\n  version 0.1.0\n  edition 0.4\n\nboundaries\n  m\n    may Console[print]\n\n"
                   "run\n  entry m\n  grants\n    console\n    serve \"http://127.0.0.1:8082\"\n"
                   "      at most 600 per minute\n      at most 256 at once\n"
                   "    http \"https://a.example\" get\n      at most 10 per second\n"
                   "    http \"https://b.example\" get\n")
        write(f"{CONFORMANCE}/types/i/ita.una", granted)
        # A case whose run stops at a run-time fault, which `una check` accepts (M2 of the
        # review of #3488).
        write(f"{CONFORMANCE}/types/j/ita.una", manifest)
        write(f"{CONFORMANCE}/types/j/src/main.una", case(["error U6003 at src/main.una:5:1"], body="module m\n-- key: j\n"))
        write(f"{CONFORMANCE}/types/i/src/main.una", case(["error U2001 at src/main.una:5:1"]))
        # A package of examples/ at the base, for the grants of stage 2 (#3478).
        kept = "ita kept\n  version 0.1.0\n  edition 0.5\n\nrun\n  entry m\n  grants\n    console\n"
        write("examples/kept/ita.una", kept)
        write("examples/kept/src/main.una", "module m\n-- key: kept\n")
        # One package of each other part of the corpus: a part with none makes the gate INCOMPLETE.
        for part in ("docs/std/examples/std.x/Kept", "scripts/security-hunt/fixtures/corpus/kept"):
            write(f"{part}/ita.una", kept)
            write(f"{part}/src/main.una", "module m\n")
        sh("add", "-A")
        sh("commit", "-q", "-m", "base")
        sh("tag", "v0.6.0")
        sh("tag", "v0.6.1-nightly.20270101")

        def scenario(name, expect_pass, edits):
            if parts.skips(results, name):
                return
            sh("checkout", "-q", "-f", "-B", f"s{len(results)}", "v0.6.0")
            sh("clean", "-q", "-fdx")
            edits()
            sh("add", "-A")
            sh("commit", "-q", "--allow-empty", "-m", name)
            try:
                _, failures, _ = compare(tmp, previous_release(tmp, "HEAD"), "HEAD")
                ok = not failures
            except Unreadable as error:
                failures, ok = [str(error)], False
            results.append((name, ok == expect_pass, failures))

        A = f"{CONFORMANCE}/types/a/src/main.una"
        def log(issue, kind, edition="0.4"):
            return f"- **x** (#{issue}, a change of the edition `{edition}` preview; kind: {kind})\n"
        log4 = log(7, "U7007")
        strict4 = log(7, "stricter")
        scenario("unchanged", True, lambda: None)
        scenario("changed, no justification", False,
                 lambda: write(A, case(["error U2002 at src/main.una:5:1"])))

        def u7007():
            write(A, case(["error U7007 at src/main.una:5:1"]))
            write(CHANGES, changes(("types/a", "0.4", "u7007", "for ever", 7)))
            write("changelog.d/7-x.md", log4)
        scenario("u7007", True, u7007)

        def u7007_unknown():
            u7007()
            write(CHANGES, changes(("types/a", "0.4", "u7007", "no such construct", 7)))
        scenario("u7007 of no ledger construct", False, u7007_unknown)

        def unsettled():
            write(A, case(["ok"]))
            write(CHANGES, changes(("types/a", "0.4", "unsettled", "the order", 7)))
            write("changelog.d/7-x.md", log(7, "unsettled point"))
        scenario("unsettled", True, unsettled)

        def unsettled_late():
            unsettled()
            text = open(os.path.join(tmp, LEDGER), encoding="utf-8").read()
            write(LEDGER, text + 'const B: &[Unsettled] = &[Unsettled { name: "late", reason: "r" }];\n')
            write(CHANGES, changes(("types/a", "0.4", "unsettled", "late", 7)))
        scenario("unsettled point declared after base", False, unsettled_late)

        moved_error = ["error U2001 at src/main.una:6:1"]  # a changed result, still refused

        def fix(expect=moved_error, line_kind="soundness fix, U4001"):
            def edits():
                write(A, case(expect))
                write(CHANGES, changes(("types/a", "0.4", "fix", "-", 8)))
                write("changelog.d/8-y.md", log(8, line_kind))
            return edits
        scenario("fix", True, fix())

        def fix_unlisted():
            write(A, case(moved_error))
            write(CHANGES, changes(("types/a", "0.4", "fix", "-", 8)))
            write("changelog.d/8-y.md", log(8, "U4001"))
        scenario("fix without a soundness or security entry", False, fix_unlisted)

        # D of Owner decision 83: the rule 6 line is strict for every kind.
        def fix_line(line):
            def edits():
                write(A, case(moved_error))
                write(CHANGES, changes(("types/a", "0.4", "fix", "-", 8)))
                write("changelog.d/8-y.md", line)
            return edits
        scenario("strict: a valid rule 6 line passes", True,
                 fix_line("- **y** (#8, a change of the edition `0.4` preview; kind: security fix, U4001)\n"))
        scenario("strict: a fragment with no `kind:` fails", False,
                 fix_line("- **y** (#8, a change of the edition `0.4` preview; a security fix, U4001)\n"))
        scenario("strict: a fragment with no `#issue` fails", False,
                 fix_line("- **y** (8, a change of the edition `0.4` preview; kind: security fix, U4001)\n"))
        scenario("strict: a fragment that cites another issue fails", False,
                 fix_line("- **y** (#80, a change of the edition `0.4` preview; kind: security fix, U4001)\n"))
        scenario("strict: a fix line that names no preview fails", False,
                 fix_line("- **y** (#8, kind: security fix, U4001)\n"))
        scenario("strict: a fix line that names another edition's preview fails", False,
                 fix_line("- **y** (#8, a change of the edition `0.5` preview; kind: security fix, U4001)\n"))

        def stricter_named_u7007():
            write(A, case(["error U2001 at src/main.una:5:1", "error U4001 at src/main.una:6:1"]))
            write(CHANGES, changes(("types/a", "0.4", "stricter", "-", 7)))
            write("changelog.d/7-x.md", log4)
        scenario("strict: a stricter change whose line says another kind fails", False,
                 stricter_named_u7007)

        def stricter():
            write(A, case(["error U2001 at src/main.una:5:1", "error U4001 at src/main.una:6:1"]))
            write(CHANGES, changes(("types/a", "0.4", "stricter", "-", 7)))
            write("changelog.d/7-x.md", strict4)
        scenario("stricter", True, stricter)

        def not_stricter():
            write(A, case(["error U4001 at src/main.una:6:1"]))
            write(CHANGES, changes(("types/a", "0.4", "stricter", "-", 7)))
            write("changelog.d/7-x.md", strict4)
        scenario("stricter that drops an error", False, not_stricter)

        def no_changelog():
            write(A, case(["error U2001 at src/main.una:5:1", "error U4001 at src/main.una:6:1"]))
            write(CHANGES, changes(("types/a", "0.4", "stricter", "-", 7)))
        scenario("justified with no rule 6 entry", False, no_changelog)

        def deleted():
            remove(f"{CONFORMANCE}/types/b/src/main.una")
            remove(f"{CONFORMANCE}/types/b/ita.una")
        scenario("deleted", False, deleted)

        def deleted_u7007():
            deleted()
            write(CHANGES, changes(("types/b", "0.4", "u7007", "for ever", 7)))
            write("changelog.d/7-x.md", log4)
        scenario("deleted, construct removed (u7007)", True, deleted_u7007)

        def renamed():
            os.rename(os.path.join(tmp, CONFORMANCE, "types/c"), os.path.join(tmp, CONFORMANCE, "types/c2"))
        scenario("renamed, identical files", True, renamed)

        def renamed_changed():
            renamed()
            write(f"{CONFORMANCE}/types/c2/src/main.una",
                  case(["error U2001 at src/main.una:5:1"], body="module m2\n"))
        scenario("renamed, files changed", False, renamed_changed)

        def stale():
            write(CHANGES, changes(("types/d", "0.4", "stricter", "-", 7)))
            write("changelog.d/7-x.md", strict4)
        scenario("justification of no change", False, stale)

        scenario("a case of a stable edition (the loose 0.1) changes", True,
                 lambda: write(f"{CONFORMANCE}/types/loose.una", case(["error U2001 at 5:1"])))

        def narrow():
            write(f"{CONFORMANCE}/types/old/src/main.una", case(["error U7007 at src/main.una:5:1"]))
            write(CHANGES, changes(("types/old", "0.3", "u7007", "for ever", 7)))
            write("changelog.d/7-x.md", log(7, "U7007", "0.3"))
        scenario("edition 0.3 justified by u7007 (rule 13)", False, narrow)

        # B2 of Owner decision 83: a source edit with the same expectations is a change.
        G = f"{CONFORMANCE}/types/g/src/main.una"
        g_expect = ["error U2001 at src/main.una:5:1"]
        scenario("B2: a source edit with no justification fails", False,
                 lambda: write(G, case(g_expect, body="module m\nconst k = 1\n")))
        scenario("B2: an edited ordinary comment passes", True,
                 lambda: write(G, case(g_expect, body="-- a comment\nmodule m\n  -- another\n")))
        scenario("B2: an edited test or spec line passes", True,
                 lambda: write(G, case(g_expect).replace("-- test: t", "-- test: renamed")))
        scenario("B2: an edited doc comment is a change", False,
                 lambda: write(G, case(g_expect, body="--- a doc comment\nmodule m\n")))
        scenario("B2: a file added to a case is a change", False,
                 lambda: write(f"{CONFORMANCE}/types/g/data.txt", "x\n"))
        scenario("B2: a loose case of a stable edition is not compared", True,
                 lambda: write(f"{CONFORMANCE}/types/loose.una", case(["ok"], body="module n\n")))

        def reformat(kind="reformat", edition="0.4", expect=g_expect, line_kind="reformat"):
            def edits():
                write(G, case(expect, body="module m\nconst k = 1\n"))
                write(CHANGES, changes(("types/g", edition, kind, "-", 9)))
                write("changelog.d/9-z.md", log(9, line_kind, edition))
            return edits
        scenario("B2: a source edit justified as reformat passes", True, reformat())
        scenario("B2: reformat with no `kind: reformat` line fails", False,
                 reformat(line_kind="stricter"))
        scenario("B2: reformat of a case whose expectations changed fails", False,
                 reformat(expect=["error U2001 at src/main.una:5:1", "error U4001 at src/main.una:6:1"]))

        def reformat_03():
            write(f"{CONFORMANCE}/types/old/src/main.una", case(["ok"], body="module m2\n"))
            write(CHANGES, changes(("types/old", "0.3", "reformat", "-", 9)))
            write("changelog.d/9-z.md", log(9, "reformat", "0.3"))
        scenario("B2: edition 0.3 admits reformat (rule 13)", True, reformat_03)

        # ADR 0121 amendment of 2026-12-22 (Owner decision 188): a conformance fix.
        def conformance(target=A, expect=tuple(moved_error), case_path="types/a", edition="0.4", ref="spec/13 §7",
                        line="- **z** (#12, `spec/13 §7`, a change of the edition `0.4` preview; "
                             "kind: conformance fix)\n", body="module m\n"):
            def edits():
                write(target, case(list(expect), body=body))
                write(CHANGES, changes((case_path, edition, "conformance-fix", ref, 12)))
                write("changelog.d/12-z.md", line)
            return edits
        scenario("conformance fix: a changed result with its spec rule passes", True, conformance())
        scenario("conformance fix: a fixture edited to keep testing its rule passes", True,
                 conformance(target=G, expect=g_expect, case_path="types/g", body="module m\nconst k = 1\n"))
        scenario("conformance fix: a `kind:` that says another kind fails", False,
                 conformance(line="- **z** (#12, `spec/13 §7`, a change of the edition `0.4` preview; "
                                  "kind: soundness fix)\n"))
        scenario("conformance fix: a rule 6 line that names no spec rule fails", False,
                 conformance(line="- **z** (#12, a change of the edition `0.4` preview; kind: conformance fix)\n"))
        scenario("conformance fix: a rule 6 line that names another spec rule fails", False,
                 conformance(line="- **z** (#12, `spec/13 §6`, a change of the edition `0.4` preview; "
                                  "kind: conformance fix)\n"))
        scenario("conformance fix: a `ref` that is not a spec rule fails", False,
                 conformance(ref="-", line="- **z** (#12, -, a change of the edition `0.4` preview; "
                                           "kind: conformance fix)\n"))
        scenario("conformance fix: a spec rule whose section the candidate lacks fails", False,
                 conformance(ref="spec/13 §9", line="- **z** (#12, `spec/13 §9`, a change of the edition "
                                                    "`0.4` preview; kind: conformance fix)\n"))
        scenario("conformance fix: a spec rule whose file the candidate lacks fails", False,
                 conformance(ref="spec/12 §7", line="- **z** (#12, `spec/12 §7`, a change of the edition "
                                                    "`0.4` preview; kind: conformance fix)\n"))
        # #3478, item 2: the spec rule is in the base's specification too.
        def spec_added():
            conformance(ref="spec/13 §9", line="- **z** (#12, `spec/13 §9`, a change of the edition "
                                               "`0.4` preview; kind: conformance fix)\n")()
            write(SPEC, SPEC_TEXT + "\n## 9. A rule written in the window\n")
        scenario("conformance fix: a spec rule the candidate adds and the base lacks fails", False, spec_added)

        # #3478, item 3: the spec rule is matched exactly, and the `kind:` item begins with its word.
        def rule_line(ref, named=None, kind="conformance fix"):
            return conformance(ref=ref, line=f"- **z** (#12, `{named or ref}`, a change of the edition "
                                             f"`0.4` preview; kind: {kind})\n")
        scenario("conformance fix: a line that names `spec/13 §70` does not name `spec/13 §7`", False,
                 rule_line("spec/13 §7", "spec/13 §70"))
        scenario("conformance fix: a line that names `spec/13 §7 rule 2` does not name `spec/13 §7`", False,
                 rule_line("spec/13 §7", "spec/13 §7 rule 2"))
        scenario("conformance fix: a spec rule with a numbered rule of its section passes", True,
                 rule_line("spec/13 §7 rule 2"))
        scenario("conformance fix: a line that names `rule 20` does not name `rule 2`", False,
                 rule_line("spec/13 §7 rule 2", "spec/13 §7 rule 20"))
        scenario("conformance fix: a rule number its section lacks fails", False, rule_line("spec/13 §7 rule 99"))
        scenario("conformance fix: a rule number of another section fails", False, rule_line("spec/13 §7 rule 3"))
        scenario("conformance fix: a `ref` with trailing text fails", False, rule_line("spec/13 §7 x"))
        scenario("conformance fix: a `kind:` that negates the kind fails", False,
                 rule_line("spec/13 §7", kind="soundness fix, not a conformance fix"))

        # #3478, item 1: the bound of item 3 of the amendment of 2026-12-22.
        looser_line = ("- **z** (#12, `spec/13 §7`, a change of the edition `0.4` preview; "
                       "kind: conformance fix, looser)\n")
        scenario("bound: a conformance fix that makes a refused case accepted, line silent on looser, fails",
                 False, conformance(expect=("ok",)))
        scenario("bound: a conformance fix that makes a refused case accepted, line says looser, passes",
                 True, conformance(expect=("ok",), line=looser_line))
        scenario("bound: a line that says `not looser` does not say looser", False,
                 conformance(expect=("ok",), line=looser_line.replace("fix, looser", "fix, not looser")))
        # Item 3 bounds conformance fixes only; rule 17 lets a soundness or security fix change any
        # edition, so these pass, and a change to that shows here.
        scenario("not bound: a fix that makes a refused case accepted, line silent on looser, passes", True,
                 fix(expect=["ok"]))

        def with_grant(spec, target=A, expect=moved_error):
            return lambda: write(target, case(expect).replace("-- expect:", f"-- grant: {spec}\n-- expect:", 1))
        def then(*steps):
            return lambda: [step() for step in steps]
        scenario("bound: a conformance fix whose case gains a grant fails", False,
                 then(conformance(), with_grant("net")))
        scenario("bound: a conformance fix whose case gains a grant fails, even when its line says looser",
                 False, then(conformance(line=looser_line), with_grant("net")))
        scenario("not bound: a fix whose case gains a grant passes", True, then(fix(), with_grant("net")))
        I = f"{CONFORMANCE}/types/i/src/main.una"
        scenario("bound: a `grant:` of a grant the case's manifest holds is not gained, passes", True,
                 then(conformance(target=I, case_path="types/i"), with_grant("console", I)))
        scenario("bound: a grant the case's manifest gains fails", False,
                 then(conformance(target=I, case_path="types/i"),
                      lambda: write(f"{CONFORMANCE}/types/i/ita.una", granted + "    clock\n")))

        # H2 of the review of #3488: a grant and its limit lines are one grant.
        def i_manifest(old, new):
            assert old in granted, old
            return then(conformance(target=I, case_path="types/i"),
                        lambda: write(f"{CONFORMANCE}/types/i/ita.una", granted.replace(old, new)))
        A_LIMIT = '    http "https://a.example" get\n      at most 10 per second\n'
        scenario("bound: a limit line dropped from a grant widens it: fails", False,
                 i_manifest(A_LIMIT, '    http "https://a.example" get\n'))
        scenario("bound: a limit line moved to another grant widens it: fails", False,
                 i_manifest(A_LIMIT + '    http "https://b.example" get\n',
                            '    http "https://a.example" get\n    http "https://b.example" get\n'
                            '      at most 10 per second\n'))
        scenario("bound: a limit line dropped from a `serve` grant (examples/proxy's shape) fails", False,
                 i_manifest("      at most 256 at once\n", ""))
        scenario("bound: the limit lines of a grant reordered are the same grant: passes", True,
                 i_manifest("      at most 600 per minute\n      at most 256 at once\n",
                            "      at most 256 at once\n      at most 600 per minute\n"))

        def shapes():
            """Every limit or item line of examples/proxy's and examples/orders' grants, dropped,
            widens its grant (H2 of the review of #3488)."""
            proxy = ('ita proxy\n  version 0.1.0\n  edition 0.4\n\nrun\n  entry proxy\n  grants\n'
                     '    serve "http://127.0.0.1:8082"\n      at most 600 per minute\n      at most 256 at once\n'
                     '    http "https://upstream.example" get\n')
            orders = ('ita orders\n  version 0.1.0\n  edition 0.4\n\nrun\n  grants\n'
                      '    serve "http://127.0.0.1:8081"\n      at most 6000 per minute\n      body at most 64 KiB\n'
                      '    http "http://127.0.0.1:5984" get, put\n\nserve\n  module api\n')
            missed = []
            for text in (proxy, orders):
                for line in text.splitlines(keepends=True):
                    if line.startswith("      ") and not manifest_grants(text.replace(line, "", 1), None) \
                            - manifest_grants(text, None):
                        missed.append(line.strip())
            return missed
        missed = shapes()
        results.append(("bound: each limit line of examples/proxy and examples/orders, dropped, widens its grant",
                        not missed, missed))

        # M1 of the review of #3488: a ceiling (`may`) and trust widen authority too.
        scenario("bound: a `may` ceiling widened fails", False,
                 i_manifest("    may Console[print]\n", "    may Console[print, read]\n"))
        scenario("bound: a `may` ceiling dropped narrows it: passes", True,
                 i_manifest("  m\n    may Console[print]\n", "  m\n"))
        scenario("bound: a need with a `may` ceiling added fails", False,
                 i_manifest("boundaries\n", 'needs\n  util from path "dep"\n    may Console[print]\n\nboundaries\n'))
        scenario("bound: a trusted dependency module added fails", False,
                 i_manifest("boundaries\n", 'trust\n  util modules util.raw\n\nboundaries\n'))
        scenario("bound: a trusted module added fails", False,
                 i_manifest("boundaries\n", "trusted\n  m\n\nboundaries\n"))

        # H1 of the review of #3488: a case moved escapes no bound.
        def replaced():
            remove(A)
            remove(f"{CONFORMANCE}/types/a/ita.una")
            write(f"{CONFORMANCE}/types/z/ita.una", manifest)
            write(f"{CONFORMANCE}/types/z/src/main.una",
                  case(["ok"]).replace("-- expect:", "-- grant: console\n-- expect:", 1))
            write(CHANGES, changes(("types/a", "0.4", "conformance-fix", "spec/13 §7", 12)))
            write("changelog.d/12-z.md", "- **z** (#12, `spec/13 §7`, a change of the edition `0.4` preview; "
                                         "kind: conformance fix)\n")
        scenario("bound: a conformance fix of a case replaced by another path fails", False, replaced)

        def moved_and_accepted():
            conformance(expect=("ok",))()
            write(f"{CONFORMANCE}/types/a/ita.una", "ita c\n  version 0.1.0\n  edition 0.5\n")
            write(A, case(["ok"]).replace("-- expect:", "-- grant: console\n-- expect:", 1))
        scenario("bound: a conformance fix of a case moved to another edition fails", False, moved_and_accepted)

        # M2 of the review of #3488: a run-time fault is not a refusal.
        J = f"{CONFORMANCE}/types/j/src/main.una"
        scenario("bound: a conformance fix from a run-time fault (U6003) to ok, line silent on looser, passes",
                 True, conformance(target=J, case_path="types/j", expect=("ok",), body="module m\n-- key: j\n"))
        scenario("bound: a conformance fix from a check error to a run-time fault, line silent on looser, fails",
                 False, conformance(expect=("error U6003 at src/main.una:5:1",)))

        # L2 of the review of #3488: tokens and section boundaries.
        scenario("conformance fix: a line that names `spec/13 §7a` does not name `spec/13 §7`", False,
                 rule_line("spec/13 §7", "spec/13 §7a"))
        scenario("conformance fix: a line that names `xspec/13 §7` does not name `spec/13 §7`", False,
                 rule_line("spec/13 §7", "xspec/13 §7"))
        scenario("conformance fix: a kind word after the `kind:` clause's `)` does not count", False,
                 conformance(line="- **z** (#12, `spec/13 §7`, a change of the edition `0.4` preview; "
                                  "kind: soundness fix), conformance fix\n"))
        scenario("bound: `looser-ish` does not say looser", False,
                 conformance(expect=("ok",), line=looser_line.replace("fix, looser", "fix, looser-ish")))
        scenario("bound: `looser` in backquotes says looser", True,
                 conformance(expect=("ok",), line=looser_line.replace("fix, looser", "fix, `looser`")))
        scenario("bound: a second `kind:` clause that says looser counts", True,
                 conformance(expect=("ok",), line=looser_line.replace("fix, looser", "fix; kind: looser")))

        scenario("conformance fix: edition 0.3 admits none whose expectations change", False,
                 conformance(target=f"{CONFORMANCE}/types/old/src/main.una", expect=("error U2001 at src/main.una:5:1",),
                             case_path="types/old", edition="0.3",
                             line="- **z** (#12, `spec/13 §7`, a change of the edition `0.3` preview; "
                                  "kind: conformance fix)\n"))

        def moved():
            write(f"{CONFORMANCE}/types/e/ita.una", "ita c\n  version 0.1.0\n  edition 0.5\n")
        scenario("a case moved to another edition", False, moved)

        def seal_moves():
            write(SEAL, 'pub const SEAL: &str = "ita seal\\n  edition 0.4\\n";\n')
        scenario("the loose edition becomes a preview: additions only", True, seal_moves)

        def grant_added():
            write(f"{CONFORMANCE}/types/f/src/main.una",
                  "-- test: t\n-- spec: spec/13 §7\n-- expect: error U2001 at src/main.una:5:1\n"
                  "-- grant: console\nmodule m\n")
        scenario("a grant added", False, grant_added)

        def bad_toml():
            write(CHANGES, "schema = 1\n")
        scenario("an unreadable preview-changes.toml", False, bad_toml)

        # M2 of the review of #3385: an `is_preview` that the markers of `spec/13 §7` do not confirm
        # (this repository's have no 0.5), or that cannot be read, stops the gate. The stable mode has
        # its own tests (stable.py).
        scenario("an edition of G6 no longer a preview in `is_preview` stops the gate", False,
                 lambda: write(MANIFEST, is_preview("Edition::V0_1 | Edition::V0_2 | Edition::V0_5",
                                                    "Edition::V0_3 | Edition::V0_4")))
        scenario("an `is_preview` the gate cannot read stops it", False,
                 lambda: write(MANIFEST, "impl Edition {}\n"))
        scenario("`is_preview` with an edition added after G6's passes", True,
                 lambda: write(MANIFEST, is_preview("Edition::V0_1 | Edition::V0_2",
                                                    "Edition::V0_3 | Edition::V0_4 | Edition::V0_5 | Edition::V0_6")))

        # --- stage 2, the differential (ADR 0144 G6, its Conformance list) ----------------------
        # Two stand-in binaries, `old` and `new`, read what each command prints from the file that
        # FAKE_BEHAVIOR names, by the key of the program (a `-- key:` comment in its source) and
        # the binary's role; what is not named there is the same for both, but for the report's
        # linker line, a volatile field that names each binary's version. A front in sh gives that
        # answer without starting Python (fixture.py).
        fake = os.path.join(tmp, ".fake")
        os.makedirs(fake, exist_ok=True)
        stand_in = (
            "#!/usr/bin/env python3\n"
            "import json, os, re, sys, hashlib\n"
            "ROLE = %r\n"
            "if sys.argv[1] == '--version':\n"
            "    print('una 0.6.0\\neditions: 0.1, 0.2, 0.3, 0.4, 0.5')\n"
            "    sys.exit(0)\n"
            "cmd = sys.argv[2]\n"
            "if cmd == '--version':\n"
            "    doc = {'schema': 'una.version/1', 'version': os.environ.get('FAKE_VERSION', '0.6.0')}\n"
            "    if os.environ.get('FAKE_COMMIT'):\n"
            "        doc['commit'] = os.environ['FAKE_COMMIT']\n"
            "    print(json.dumps(doc))\n"
            "    sys.exit(0)\n"
            "src = ''\n"
            "for base, _, names in os.walk('.'):\n"
            "    for n in sorted(names):\n"
            "        if n.endswith('.una'):\n"
            "            src += open(os.path.join(base, n), encoding='utf-8').read()\n"
            "m = re.search(r'-- key: (\\w+)', src)\n"
            "key = m.group(1) if m else ''\n"
            "beh = json.load(open(os.environ['FAKE_BEHAVIOR'])) if os.environ.get('FAKE_BEHAVIOR') else {}\n"
            "default = {'check': {'schema': 'una.diagnostics/1', 'diagnostics': []},\n"
            "           'obligations': {'schema': 'una.obligations/1', 'obligations': []},\n"
            "           'report': {'schema': 'una.report/3', 'native': {'linker': 'una ' + ROLE}},\n"
            "           'core': {'schema': 'una.core/1', 'modules': []},\n"
            "           'run': {'schema': 'una.run/1', 'status': 'ok', 'output': [], 'trace': []},\n"
            "           'test': {'schema': 'una.test/2', 'tests': []}}\n"
            "out = beh.get(key, {}).get(cmd, {}).get(ROLE, default[cmd])\n"
            "if isinstance(out, dict) and 'raw' in out:\n"
            "    sys.stdout.write(out['raw'])\n"
            "    sys.stderr.write(out.get('stderr', ''))\n"
            "    sys.exit(out['exit'])\n"
            "if out == 'wallclock-once':\n"
            "    mark = os.path.join(os.environ['FAKE_STATE'], ROLE + '-' + key)\n"
            "    out = default[cmd] if os.path.exists(mark) else 'wallclock'\n"
            "    open(mark, 'w').close()\n"
            "if out == 'wallclock':\n"
            "    out = {'schema': 'una.obligations/1', 'obligations': [{'id': 'o1', 'status': 'unknown', 'reason': 'wallclock'}]}\n"
            "print(json.dumps(out))\n"
            "sys.exit(1 if isinstance(out, dict) and out.get('diagnostics') else 0)\n")
        binaries = []
        for role in ("old", "new"):
            path = os.path.join(fake, role)
            with open(path, "w", encoding="utf-8") as f:
                f.write(stand_in % role)
            os.chmod(path, 0o755)
            binaries.append(fixture.front(os.path.join(fake, f"front-{role}"), path, role, '"${FAKE_BEHAVIOR-}"'))
        os.environ["FAKE_STATE"] = fake
        behavior_file = os.path.join(fake, "behavior.json")
        # H1 of the review of #3385: a broken binary, which prints nothing and exits 2.
        broken = os.path.join(fake, "broken")
        with open(broken, "w", encoding="utf-8") as f:
            f.write("#!/bin/sh\n[ \"$1\" = --version ] && echo 'editions: 0.3, 0.4, 0.5' && exit 0\nexit 2\n")
        os.chmod(broken, 0o755)

        def raises(call):
            try:
                call()
            except Unreadable:
                return True
            return False

        def scenario2(name, expected, behavior, edits=lambda: None, bins=None, hunt=None,
                      override=False, env=None, want_log=None):
            if parts.skips(results, name):
                return
            with open(behavior_file, "w", encoding="utf-8") as f:
                json.dump(behavior, f)
            os.environ["FAKE_BEHAVIOR"] = behavior_file
            for leftover in os.listdir(fake):
                if leftover.startswith(("old-", "new-")):
                    os.remove(os.path.join(fake, leftover))
            sh("checkout", "-q", "-f", "-B", f"s{len(results)}", "v0.6.0")
            sh("clean", "-q", "-fdx", "-e", ".fake")
            edits()
            sh("add", "-A", "--", ".", ":!.fake")
            sh("commit", "-q", "--allow-empty", "-m", name)
            saved = {k: os.environ.get(k) for k in (env or {})}
            os.environ.update(env or {})
            log, incomplete = [], []
            try:
                log, failures, incomplete = compare(tmp, previous_release(tmp, "HEAD"), "HEAD",
                                                    tuple(bins or binaries), 2, differential.VOLATILE,
                                                    hunt or (lambda *_: ([], {}, ())), override, served=())
                verdict = "FAIL" if failures else "INCOMPLETE" if incomplete else "PASS"
            except Unreadable as error:
                failures, verdict = [str(error)], "UNREADABLE"
            finally:
                for k, v in saved.items():
                    if v is None:
                        os.environ.pop(k, None)
                    else:
                        os.environ[k] = v
            ok = verdict == expected and (want_log is None or any(want_log in line for line in log + incomplete))
            results.append((name, ok, failures + incomplete + [f"verdict {verdict}"]))

        H = f"{CONFORMANCE}/types/h/src/main.una"
        def d(code, message="m", severity="error"):
            return {"code": code, "severity": severity, "message": message, "primary": {"file": "src/main.una"}}
        diag = {"schema": "una.diagnostics/1", "diagnostics": [d("U2001")]}
        diag2 = {"schema": "una.diagnostics/1", "diagnostics": [d("U2001"), d("U4001", "n")]}
        diag_warning = {"schema": "una.diagnostics/1", "diagnostics": [d("U2001"), d("U7017", "w", "warning")]}
        scenario2("differential: the same outputs, the volatile linker line apart, pass", "PASS", {})
        scenario2("differential: a message alone differs, which is not compared", "PASS",
                  {"h": {"check": {"old": diag, "new": dict(diag, diagnostics=[
                      d("U2001", "another text")])}}})
        scenario2("differential: a trace differs with the same expectations: FAIL", "FAIL",
                  {"h": {"run": {"new": {"schema": "una.run/1", "status": "ok", "output": [],
                                         "trace": [{"seq": 1}]}}}})
        scenario2("differential: an obligation's status differs: FAIL", "FAIL",
                  {"h": {"obligations": {"old": {"schema": "una.obligations/1", "obligations": [
                      {"id": "o1", "status": "proven"}]}, "new": {"schema": "una.obligations/1",
                      "obligations": [{"id": "o1", "status": "refuted"}]}}}})
        scenario2("differential: a value of the report differs: FAIL", "FAIL",
                  {"h": {"report": {"new": {"schema": "una.report/3", "native": {"linker": "x"},
                                            "proven": {"semantic": 1}}}}})
        scenario2("differential: a value of the Core export differs: FAIL", "FAIL",
                  {"h": {"core": {"new": {"schema": "una.core/1", "modules": [{"path": "m"}]}}}})

        def new_case():
            write(f"{CONFORMANCE}/types/n/ita.una", manifest)
            write(f"{CONFORMANCE}/types/n/src/main.una", case(["ok"], body="module m\n-- key: n\n"))
        scenario2("differential: a new case that the previous binary rejects and the candidate accepts: FAIL",
                  "FAIL", {"n": {"check": {"old": diag}}}, new_case)
        scenario2("differential: a new case that both binaries treat alike passes", "PASS", {}, new_case)

        def rename_h():
            os.rename(os.path.join(tmp, CONFORMANCE, "types/h"), os.path.join(tmp, CONFORMANCE, "types/h2"))
        scenario2("differential: a case renamed with byte-identical files passes", "PASS", {}, rename_h)
        scenario2("differential: a wall-clock unknown that persists after one re-run: INCOMPLETE",
                  "INCOMPLETE", {"h": {"obligations": {"new": "wallclock"}}})
        scenario2("differential: a wall-clock unknown that its re-run clears passes", "PASS",
                  {"h": {"obligations": {"new": "wallclock-once"}}})

        def justify(kind, line_kind, issue=11):
            def edits():
                write(CHANGES, changes(("types/h", "0.4", kind, "-", issue)))
                write(f"changelog.d/{issue}-h.md", log(issue, line_kind))
            return edits
        report_differs = {"h": {"report": {"new": {"schema": "una.report/3", "native": {"linker": "x"},
                                                   "proven": {"semantic": 1}}}}}
        scenario2("differential: a difference justified as a soundness fix passes", "PASS",
                  report_differs, justify("fix", "soundness fix"))
        scenario2("differential: a fix whose rule 6 line says no soundness or security fails", "FAIL",
                  report_differs, justify("fix", "U4001"))
        scenario2("differential: stricter, the candidate keeps every error and adds one, passes", "PASS",
                  {"h": {"check": {"old": diag, "new": diag2}}}, justify("stricter", "stricter"))
        scenario2("differential: stricter that drops an error fails", "FAIL",
                  {"h": {"check": {"old": diag2, "new": diag}}}, justify("stricter", "stricter"))
        scenario2("differential: stricter by an added warning alone fails (rule 5: an added error)", "FAIL",
                  {"h": {"check": {"old": diag, "new": diag_warning}}}, justify("stricter", "stricter"))
        def justify_conformance(line, ref="spec/13 §7"):
            def edits():
                write(CHANGES, changes(("types/h", "0.4", "conformance-fix", ref, 11)))
                write("changelog.d/11-h.md", line)
            return edits

        def conf2(ref, named=None, kind="conformance fix"):
            return justify_conformance(f"- **x** (#11, `{named or ref}`, a change of the edition `0.4` preview; "
                                       f"kind: {kind})\n", ref)
        scenario2("differential: a difference justified as a conformance fix with its spec rule passes", "PASS",
                  report_differs, justify_conformance(
                      "- **x** (#11, `spec/13 §7`, a change of the edition `0.4` preview; kind: conformance fix)\n"))
        scenario2("differential: a conformance fix whose rule 6 line names no spec rule fails", "FAIL",
                  report_differs, justify_conformance(
                      "- **x** (#11, a change of the edition `0.4` preview; kind: conformance fix)\n"))
        # #3478: the stage-2 spec check, the base's spec, and the bound.
        scenario2("differential: a conformance fix whose spec rule the candidate lacks fails", "FAIL",
                  report_differs, then(justify_conformance(
                      "- **x** (#11, `spec/13 §9`, a change of the edition `0.4` preview; kind: conformance fix)\n"),
                      lambda: write(CHANGES, changes(("types/h", "0.4", "conformance-fix", "spec/13 §9", 11)))))
        scenario2("differential: a conformance fix whose spec rule the base lacks fails", "FAIL",
                  report_differs, then(justify_conformance(
                      "- **x** (#11, `spec/13 §9`, a change of the edition `0.4` preview; kind: conformance fix)\n"),
                      lambda: write(CHANGES, changes(("types/h", "0.4", "conformance-fix", "spec/13 §9", 11))),
                      lambda: write(SPEC, SPEC_TEXT + "\n## 9. A rule written in the window\n")))
        accepts = {"h": {"check": {"old": diag}}}
        scenario2("differential: a conformance fix that the previous binary refuses and the candidate's "
                  "accepts, line silent on looser, fails", "FAIL", accepts, justify_conformance(
                      "- **x** (#11, `spec/13 §7`, a change of the edition `0.4` preview; kind: conformance fix)\n"))
        scenario2("differential: the same, line says looser, passes", "PASS", accepts, justify_conformance(
                      "- **x** (#11, `spec/13 §7`, a change of the edition `0.4` preview; kind: conformance fix, "
                      "looser)\n"))
        scenario2("differential: not bound: a fix that the previous binary refuses and the candidate's "
                  "accepts, line silent on looser, passes", "PASS", accepts, justify("fix", "soundness fix"))

        def justify_kept(grants="", kind="conformance-fix"):
            def edits():
                write("examples/kept/ita.una", kept + grants)
                if kind == "fix":
                    write(CHANGES, changes(("examples/kept", "0.5", "fix", "-", 13)))
                    write("changelog.d/13-k.md", log(13, "soundness fix", "0.5"))
                else:
                    write(CHANGES, changes(("examples/kept", "0.5", "conformance-fix", "spec/13 §7", 13)))
                    write("changelog.d/13-k.md", "- **k** (#13, `spec/13 §7`, a change of the edition `0.5` "
                                                 "preview; kind: conformance fix)\n")
            return edits
        kept_differs = {"kept": {"report": {"new": {"schema": "una.report/3", "native": {"linker": "x"},
                                                    "proven": {"semantic": 1}}}}}
        scenario2("differential: a conformance fix of a package of examples/ that keeps its grants passes",
                  "PASS", kept_differs, justify_kept())
        scenario2("differential: a conformance fix of a package of examples/ that gains a grant fails", "FAIL",
                  kept_differs, justify_kept("    clock\n"))
        scenario2("differential: not bound: a fix of a package of examples/ that gains a grant passes", "PASS",
                  kept_differs, justify_kept("    clock\n", kind="fix"))
        # L3 of the review of #3488: the checks of stage 1, at stage 2 too.
        for name, ref, named, kind, verdict in (
                ("a line that names `spec/13 §70` does not name `spec/13 §7`", "spec/13 §7", "spec/13 §70", None, "FAIL"),
                ("a line that names `spec/13 §7 rule 2` does not name `spec/13 §7`", "spec/13 §7", "spec/13 §7 rule 2",
                 None, "FAIL"),
                ("a line that names `rule 20` does not name `rule 2`", "spec/13 §7 rule 2", "spec/13 §7 rule 20", None,
                 "FAIL"),
                ("a numbered rule of its section passes", "spec/13 §7 rule 2", None, None, "PASS"),
                ("a rule number its section lacks fails", "spec/13 §7 rule 99", None, None, "FAIL"),
                ("a rule number of another section fails", "spec/13 §7 rule 3", None, None, "FAIL"),
                ("a `ref` with trailing text fails", "spec/13 §7 x", None, None, "FAIL"),
                ("a `kind:` that negates the kind fails", "spec/13 §7", None, "soundness fix, not a conformance fix",
                 "FAIL")):
            scenario2(f"differential: conformance fix: {name}", verdict, report_differs,
                      conf2(ref, named, kind or "conformance fix"))
        scenario2("differential: bound: a line that says `not looser` does not say looser", "FAIL", accepts,
                  conf2("spec/13 §7", kind="conformance fix, not looser"))
        scenario2("differential: bound: a run-time fault (U6003) turned into a run that ends, line silent on "
                  "looser, passes", "PASS",
                  {"h": {"run": {"old": {"schema": "una.run/1", "status": "error", "output": [], "trace": []}}}},
                  conf2("spec/13 §7"))

        def i_keyed(grant=None):
            def edits():
                text = case(["error U2001 at src/main.una:6:1"], body="module m\n-- key: i\n")
                write(f"{CONFORMANCE}/types/i/src/main.una",
                      text if grant is None else text.replace("-- expect:", f"-- grant: {grant}\n-- expect:", 1))
                write(CHANGES, changes(("types/i", "0.4", "conformance-fix", "spec/13 §7", 14)))
                write("changelog.d/14-i.md", "- **i** (#14, `spec/13 §7`, a change of the edition `0.4` preview; "
                                             "kind: conformance fix)\n")
            return edits
        i_differs = {"i": {"report": {"new": {"schema": "una.report/3", "native": {"linker": "x"},
                                              "proven": {"semantic": 1}}}}}
        scenario2("differential: bound: a `grant:` of a grant the case's manifest holds is not gained, passes",
                  "PASS", i_differs, i_keyed("console"))
        scenario2("differential: bound: a conformance case that gains a `grant:` fails", "FAIL", i_differs,
                  i_keyed("net"))
        scenario2("differential: bound: a gained grant fails even when the line says looser", "FAIL", kept_differs,
                  then(justify_kept("    clock\n"),
                       lambda: write("changelog.d/13-k.md", "- **k** (#13, `spec/13 §7`, a change of the edition "
                                                            "`0.5` preview; kind: conformance fix, looser)\n")))

        # H1 of the review of #3488: a renamed program gains every grant it has.
        def h_renamed():
            os.rename(os.path.join(tmp, CONFORMANCE, "types/h"), os.path.join(tmp, CONFORMANCE, "types/h2"))
            path = os.path.join(tmp, CONFORMANCE, "types/h2/src/main.una")
            text = open(path, encoding="utf-8").read()
            write(f"{CONFORMANCE}/types/h2/src/main.una", text.replace("-- grant: console\n",
                                                                         "-- grant: console\n-- grant: clock\n"))
            write(CHANGES, changes(("types/h", "0.4", "conformance-fix", "spec/13 §7", 11),
                                   ("types/h2", "0.4", "conformance-fix", "spec/13 §7", 11)))
            write("changelog.d/11-h.md", "- **x** (#11, `spec/13 §7`, a change of the edition `0.4` preview; "
                                         "kind: conformance fix)\n")
        scenario2("differential: bound: a case renamed with a grant added fails", "FAIL", report_differs, h_renamed)

        def kept_renamed():
            os.rename(os.path.join(tmp, "examples/kept"), os.path.join(tmp, "examples/kept2"))
            write("examples/kept2/ita.una", kept + "    clock\n")
            write(CHANGES, changes(("examples/kept", "0.5", "conformance-fix", "spec/13 §7", 13),
                                   ("examples/kept2", "0.5", "conformance-fix", "spec/13 §7", 13)))
            write("changelog.d/13-k.md", "- **k** (#13, `spec/13 §7`, a change of the edition `0.5` preview; "
                                         "kind: conformance fix)\n")
        scenario2("differential: bound: a package of examples/ renamed with a grant added fails", "FAIL",
                  kept_differs, kept_renamed)
        scenario2("differential: a reformat never justifies a difference", "FAIL",
                  report_differs, justify("reformat", "reformat"))
        scenario2("differential: a justification of no change fails", "FAIL", {}, justify("fix", "soundness fix"))

        def example():
            write("examples/demo/ita.una", "ita demo\n  version 0.1.0\n  edition 0.5\n")
            write("examples/demo/src/main.una", "module m\n-- key: demo\n")
        scenario2("differential: a package of examples/ whose report differs: FAIL", "FAIL",
                  {"demo": {"report": {"new": {"schema": "una.report/3", "native": {"linker": "x"},
                                               "proven": {"semantic": 1}}}}}, example)

        # M4 of the review of #3385: a package of examples/ with a `run` entry runs too (G6 item
        # 3), and one with a `drive` section too; one that grants `serve` is not run, which makes
        # the gate INCOMPLETE, and the log names it (#3389).
        run_differs = {"run": {"new": {"schema": "una.run/1", "status": "ok", "output": ["x"], "trace": []}}}
        scenario2("differential: a package of examples/ with no run entry is not run, and the log says so", "PASS",
                  {"demo": run_differs}, example, want_log="no `una run` called for (examples): ")

        def example_entry():
            write("examples/demo/ita.una", "ita demo\n  version 0.1.0\n  edition 0.5\n\n"
                                           "run\n  entry m\n  grants\n    console\n")
            write("examples/demo/src/main.una", "module m\n-- key: demo\n")
        scenario2("differential: a package of examples/ with a run entry whose output differs: FAIL",
                  "FAIL", {"demo": run_differs}, example_entry)

        def example_serve():
            write("examples/demo/ita.una", "ita demo\n  version 0.1.0\n  edition 0.5\n\n"
                                           "run\n  entry m\n  grants\n    serve \"http://127.0.0.1:1\"\n")
            write("examples/demo/src/main.una", "module m\n-- key: demo\n")
        scenario2("differential: a package of examples/ that serves is not run: INCOMPLETE, and the log says so",
                  "INCOMPLETE", {"demo": run_differs}, example_serve,
                  want_log="not run with `una run`: examples/demo")
        scenario2("differential: the other commands of a package that serves are compared: FAIL", "FAIL",
                  {"demo": {"check": {"old": diag}}}, example_serve)

        def std_serve():
            write("docs/std/examples/std.host/Demo/ita.una",
                  "ita demo\n  version 0.1.0\n  edition 0.5\n\nrun\n  grants\n    serve \"http://127.0.0.1:1\"\n")
            write("docs/std/examples/std.host/Demo/src/main.una", "module m\n-- key: demo\n")
        scenario2("differential: a package of docs/std/examples/ that serves is not run: INCOMPLETE", "INCOMPLETE",
                  {"demo": run_differs}, std_serve,
                  want_log="not run with `una run`: docs/std/examples/std.host/Demo")

        def example_drive():
            write("examples/demo/ita.una", "ita demo\n  version 0.1.0\n  edition 0.5\n\n"
                                           "run\n  grants\n    console\n\ndrive\n  module m\n  ticks 500\n")
            write("examples/demo/src/main.una", "module m\n-- key: demo\n")
        scenario2("differential: a package of examples/ with a drive section whose output differs: FAIL",
                  "FAIL", {"demo": run_differs}, example_drive)
        results.append(("differential: a driven package runs for a fixed number of iterations, on the virtual clock",
                        differential.commands_for("examples", "drive")[2]
                        == ("--virtual-time", "--stop-after-iterations", "5"), []))

        # H1 of the review of #3385: outputs that are not the una document of their command.
        scenario2("differential: a broken binary (no output, exit 2) as both binaries: INCOMPLETE",
                  "INCOMPLETE", {}, bins=(broken, broken), want_log="gave no una document")
        scenario2("differential: non-JSON output from both binaries: INCOMPLETE", "INCOMPLETE",
                  {"h": {"check": {"old": {"raw": "oops\n", "exit": 0}, "new": {"raw": "oops\n", "exit": 0}}}})
        scenario2("differential: an internal error (exit 3) in both binaries: INCOMPLETE", "INCOMPLETE",
                  {"h": {"core": {"old": {"raw": json.dumps(diag), "exit": 3},
                                  "new": {"raw": json.dumps(diag), "exit": 3}}}})
        scenario2("differential: another command's document: INCOMPLETE", "INCOMPLETE",
                  {"h": {"report": {"old": {"raw": '{"schema": "una.core/1"}', "exit": 0},
                                    "new": {"raw": '{"schema": "una.core/1"}', "exit": 0}}}})
        refused = {"raw": "", "exit": 2, "stderr": differential.DOCUMENTED_REFUSALS[("core", 2)] + "\n"}
        scenario2("differential: a documented refusal (core of a program with dependencies) in both passes",
                  "PASS", {"h": {"core": {"old": refused, "new": refused}}})
        scenario2("differential: a documented refusal in one binary only: FAIL", "FAIL",
                  {"h": {"core": {"old": refused}}})
        scenario2("differential: exit 2 with another line on stderr and no document: INCOMPLETE", "INCOMPLETE",
                  {"h": {"core": {"old": dict(refused, stderr="error: cannot write HOME\n"),
                                  "new": dict(refused, stderr="error: cannot write HOME\n")}}})
        scenario2("differential: a rejection as una.diagnostics with exit 1 is compared and passes", "PASS",
                  {"h": {"run": {"old": {"raw": json.dumps(diag), "exit": 1},
                                 "new": {"raw": json.dumps(diag), "exit": 1}}}})
        scenario2("differential: a program printing `wallclock` is not a wall-clock unknown", "PASS",
                  {"h": {"run": {"old": {"schema": "una.run/1", "status": "ok", "output": ["wallclock"], "trace": []},
                                 "new": {"schema": "una.run/1", "status": "ok", "output": ["wallclock"], "trace": []}}}})

        # M1 of the review of #3385: a part of the corpus of G6 item 2 that is missing is never a
        # PASS. This repository has no generators, so the real slice cannot be made here.
        scenario2("differential: the hunt's fixed slice missing from the corpus: INCOMPLETE, named",
                  "INCOMPLETE", {}, hunt=hunt_slice.programs, want_log="the corpus lacks the hunt's fixed slice")

        def sliced(key, floors=()):
            def make(_base, _cand, _scope, _log, program):
                files = {"ita.una": b"ita s\n  edition 0.4\n", "src/main.una": f"module m\n-- key: {key}\n".encode()}
                return ([program("hunt-slice", "hunt/s", "0.4", "both", tuple((n, n) for n in files),
                                 ("check", "obligations", "report", "core"), (), (), floors)], files, ())
            return make
        scenario2("differential: a program of the hunt's slice that both binaries treat alike passes", "PASS", {},
                  hunt=sliced("s"))
        scenario2("differential: a program of the hunt's slice that the previous binary rejects and the candidate "
                  "accepts: FAIL", "FAIL", {"s": {"check": {"old": diag}}}, hunt=sliced("s"))
        with tempfile.TemporaryDirectory(prefix="itaoca-", dir=tmp) as work:
            home = differential.itaoca(work, (("p", "7"),))
            at = os.path.join(home, "registry", hashlib.sha256(b"p").hexdigest(), "root-version")
            with open(at, encoding="utf-8") as f:
                results.append(("hunt slice: an Itaoca holds the floors and nothing else",
                                f.read() == "7\n" and len(os.listdir(os.path.join(home, "registry"))) == 1, []))
        results.whole("hunt slice", hunt_slice.self_test, differential)
        manifest_reader.self_test(results)

        # H1 of the review of #2888: a manifest that the gate read otherwise than `una` hid a
        # server, or an entry's run.
        def packaged(text, where="examples/demo", name="ita.una"):
            def edits():
                write(f"{where}/{name}", text)
                write(f"{where}/src/main.una", "module m\n-- key: demo\n")
            return edits
        top = "ita demo\n  version 0.1.0\n  edition 0.5\n\n"
        served = 'run  -- the server\n  entry m\n  grants\n    serve "http://127.0.0.1:1"\n'
        for name, text in (("a comment on the `run` line of a server", top + served),
                           ("a comment line at column 1 in the `run` of a server",
                            top + served.replace("run  -- the server\n", "run\n-- the server\n")),
                           ("a `serve` section and no `serve` grant", top + "serve\n  module m\n"),
                           ("a `run` section that names nothing to run", top + "run\n  grants\n    console\n"),
                           ("a manifest that the gate cannot read", top + "run\n   entry m\n")):
            scenario2(f"differential: examples/: {name}: INCOMPLETE", "INCOMPLETE", {}, packaged(text),
                      want_log="not run with `una run`: examples/demo")
        for name, text in (("entry", "run  -- it\n  entry m\n"), ("driver", "drive  -- it\n  module m\n  ticks 5\n")):
            scenario2(f"differential: examples/: a comment on the line of the {name}'s section does not hide its run: FAIL",
                      "FAIL", {"demo": run_differs}, packaged(top + text))
        scenario2("differential: examples/: the entry of a una.toml runs: FAIL", "FAIL", {"demo": run_differs},
                  packaged('[package]\nname = "d"\nedition = "0.3"  # it\n\n[run]\nentry = "m"\n', name="una.toml"))
        scenario2("differential: a package below the depth of examples/ stops the gate", "UNREADABLE", {},
                  packaged(top, "examples/group/demo"))
        corpus_dir = "scripts/security-hunt/fixtures/corpus/demo"
        scenario2("differential: the hunt's corpus: an entry runs: FAIL", "FAIL", {"demo": run_differs},
                  packaged(top + "run\n  entry m\n", corpus_dir))
        scenario2("differential: the hunt's corpus: a server that a binary accepts: INCOMPLETE", "INCOMPLETE", {},
                  packaged(top + served, corpus_dir))
        scenario2("differential: the hunt's corpus: a server that both binaries reject has no run to miss: passes", "PASS",
                  {"demo": {"check": {"old": diag, "new": diag}}}, packaged(top + served, corpus_dir),
                  want_log="not run with `una run`: " + corpus_dir)
        for part in ("examples/kept", "docs/std/examples/std.x/Kept", "scripts/security-hunt/fixtures/corpus/kept"):
            scenario2(f"differential: no package under the part of {part}: INCOMPLETE", "INCOMPLETE", {},
                      lambda p=part: sh("rm", "-r", "-q", p))
        scenario2("differential: a loose case of a compared edition: INCOMPLETE", "INCOMPLETE", {},
                  lambda: (write(SEAL, 'pub const SEAL: &str = "edition 0.4";\n'),
                           write(f"{CONFORMANCE}/types/loose2.una", case(["ok"]))))
        scenario2("differential: a file of tests/conformance in no case stops the gate", "UNREADABLE", {},
                  lambda: write(f"{CONFORMANCE}/types/lost/src/main.una", case(["ok"])))
        scenario2("differential: a symbolic link in the corpus stops the gate", "UNREADABLE", {},
                  lambda: os.symlink("main.una", os.path.join(tmp, "examples/kept/src/other.una")))
        for command, bad_doc in (("check", {"schema": "una.diagnostics/1"}),
                                 ("check", {"schema": "una.diagnostics/1", "diagnostics": [{"id": "U2001"}]}),
                                 ("obligations", {"schema": "una.obligations/1", "obligations": [{"kind": "x"}]}),
                                 ("report", {"schema": "una.report/3", "diagnostics": None})):
            scenario2(f"differential: a document without what is compared ({json.dumps(bad_doc)}) from both: INCOMPLETE",
                      "INCOMPLETE", {"h": {command: {"old": bad_doc, "new": bad_doc}}})
        results.append(("differential: a loose case's directives call for its run and its tests",
                        differential.commands_for("conformance", (("expect: test-pass a", "grant: console"), ()))[:2]
                        == (("check", "obligations", "report", "core", "run", "test"), ("console",)), []))
        results.append(("a una.toml edition with a comment is read, and one that is no text stops the gate",
                        manifest_edition('[package]\nedition = "0.3"  # it\n', None, "x") == "0.3"
                        and raises(lambda: manifest_edition("[package]\nedition = 0.3\n", None, "x")), []))

        # H2 of the review of #2888: the grants of a program of the slice are in no tree of git.
        def granting(grants, revisions=("candidate",), changed=""):
            def make(_base, _cand, _scope, _log, program):
                programs, contents = [], {}
                for revision in revisions:
                    text = "ita s\n  edition 0.4\n\nrun\n  entry m\n  grants\n    console\n" \
                        + (grants if revision != "base" else "")
                    files = {"ita.una": text.encode(), "src/main.una": b"module m\n-- key: s\n" + (
                        changed.encode() if revision != "base" else b"")}
                    contents.update({f"{revision}:{n}": data for n, data in files.items()})
                    programs.append(program("hunt-slice", "hunt/s", "0.4", revision,
                                            tuple((n, f"{revision}:{n}") for n in files),
                                            ("check", "obligations", "report", "core"), (), (), ()))
                return programs, contents, ()
            return make

        def slice_fix():
            write(CHANGES, changes(("hunt/s", "0.4", "conformance-fix", "spec/13 §7", 11)))
            write("changelog.d/11-h.md", "- **x** (#11, `spec/13 §7`, a change of the edition `0.4` preview; "
                                         "kind: conformance fix)\n")
        s_differs = {"s": {"report": {"new": {"schema": "una.report/3", "native": {"linker": "x"},
                                              "proven": {"semantic": 1}}}}}
        for name, verdict, hunt in (
                ("a new program with grants gains them: fails", "FAIL", granting("    clock\n")),
                ("a program that gains a grant fails", "FAIL", granting("    clock\n", ("base", "candidate"))),
                ("a program with the same grants passes", "PASS", granting("", ("base", "candidate"), "-- x\n")),
                ("a program of both releases passes", "PASS", granting("    clock\n", ("both",))),
                ("a program that the candidate has not has unknown grants: fails", "FAIL", granting("", ("base",)))):
            scenario2(f"differential: bound: the hunt's slice: {name}", verdict, s_differs, slice_fix, hunt=hunt)

        def nested(grants):
            def edits():
                write("examples/kept/dep/ita.una", "ita dep\n  version 0.1.0\n  edition 0.5\n" + grants)
                write(CHANGES, changes(("examples/kept", "0.5", "conformance-fix", "spec/13 §7", 13)))
                write("changelog.d/13-k.md", "- **k** (#13, `spec/13 §7`, a change of the edition `0.5` preview; "
                                             "kind: conformance fix)\n")
            return edits
        scenario2("differential: bound: trust gained in the manifest of a dependency inside the package fails", "FAIL",
                  kept_differs, nested("\ntrusted\n  dep\n"))
        scenario2("differential: bound: such a dependency with no grant passes", "PASS", kept_differs, nested(""))
        console = "ita x\n  version 0.1.0\n  edition 0.5\n\nrun\n  entry m\n  grants\n    console\n"
        results.append(("bound: a comment hides no grant, and changes none",
                        manifest_grants(console.replace("run\n", "run -- c\n").replace("console", "console  -- c"), None)
                        == manifest_grants(console, None) == {"console"}, []))
        results.append(("bound: a manifest that the gate cannot read counts whole",
                        manifest_grants(console.replace("run\n", "run x\n"), None) == {"ita.una: " + console.replace(
                            "run\n", "run x\n")}, []))
        spec = GRANT_LINE.fullmatch("src/a b.una: grant: clock")
        results.append(("bound: a `grant:` directive of a file with a blank in its name is read",
                        spec is not None and spec.group(1) == "clock", []))
        for section, line in (("sources", "dep\n    path \"../d\""), ("replace", "dep\n    path \"../d\""), ("escapes", "x")):
            added = manifest_grants(console.replace("run\n", f"{section}\n  {line}\n\nrun\n"), None) - {"console"}
            results.append((f"bound: a line of `{section}` counts", [a[:len(section) + 1] for a in added] == [section + ":"],
                            sorted(added)))
        bare = collections.namedtuple("T", "text")(lambda path: Tree.text(
            collections.namedtuple("T", "rev read")("vX", lambda _: None), path))
        results.append(("a base with no CHANGELOG.md stops the gate: no line of it is new",
                        raises(lambda: window_changelog(bare, Tree(tmp, "HEAD"))), []))
        results.append(refusal_test())
        results.append(failure_test())

        # M3 of the review of #3385: a previous una that is not the digest-checked archive.
        tag_commit = git(tmp, "rev-parse", "v0.6.0^{commit}").decode().strip()
        scenario2("override: a una of the tag's version and commit passes", "PASS", {},
                  override=True, env={"FAKE_COMMIT": tag_commit[:12]})
        scenario2("override: a una that reports no commit and no recorded digest is unchecked", "INCOMPLETE",
                  {}, override=True, want_log="unchecked:")
        scenario2("override: a una of another version is unchecked", "INCOMPLETE", {},
                  override=True, env={"FAKE_VERSION": "0.6.1", "FAKE_COMMIT": tag_commit})
        scenario2("override: a una of another commit is unchecked", "INCOMPLETE", {},
                  override=True, env={"FAKE_COMMIT": "0123456789ab"})
        scenario2("override: a una that gives no version document is unchecked", "INCOMPLETE", {},
                  bins=(broken, binaries[1]), override=True, want_log="no una.version/1")
        results.whole("front", lambda rows: rows.append(fixture.front_test(stand_in)))


def on_fixture(test):
    """A group whose tests run on the repository of fixture.py."""
    def group(results):
        with tempfile.TemporaryDirectory(prefix="preview-gate-kinds-") as tmp:
            test(fixture.Fixture(sys.modules[__name__], tmp, results=results))
    return group


def scope_test(extra):
    """The editions that each stage compares."""
    def newer(expect="ok"):
        return lambda: extra.case("types/n", edition="0.6", expect=[expect])
    differs = {"n": {"check": {"old": extra.errors("U7002 1:1")}}}
    extra.scenario("scope: an edition that the base does not serve is not compared at stage 2, and the log names it",
                   "PASS", differs, newer(), "stage 2 leaves out edition 0.6")
    extra.scenario("scope: an edition that the base serves is compared", "FAIL",
                   dict(differs, **{"--version": "editions: 0.3, 0.4, 0.5, 0.6"}), newer())
    extra.scenario("scope: a base with no `editions:` line stops the gate", "UNREADABLE", {"--version": "z3: 5.1.0"})
    extra.scenario("scope: a base that lacks edition 0.3 stops the gate", "UNREADABLE", {"--version": "editions: 0.4, 0.5"})
    extra.scenario("scope: a case moved to edition 0.6 is a change of stage 1", "FAIL", {},
                   lambda: extra.case("types/h", edition="0.6"))


def servers_test(results):
    servers.self_test(results, differential, os.path.dirname(os.path.dirname(os.path.abspath(__file__))),
                      sys.modules[__name__], fixture)


# The groups of the self-test in the order of its output: how many shares each has, and its tests. The shares are
# such that no part takes much longer than another: when a group grows, measure its parts alone and change its number.
GROUPS = {
    "gate": (8, gate_test),
    "addition": (2, on_fixture(addition.self_test)),
    "moved error": (4, on_fixture(moved_error.self_test)),
    "looser": (2, on_fixture(looser.self_test)),
    "library": (3, on_fixture(library.self_test)),
    "encoding": (3, on_fixture(encoding.self_test)),
    "grants": (1, on_fixture(grants_test)),
    "internal error": (1, on_fixture(internal_error.self_test)),
    "previous error": (3, on_fixture(previous_error.self_test)),
    "stable": (8, on_fixture(stable.self_test)),
    "scope": (1, on_fixture(scope_test)),
    "servers": (1, servers_test),
}


def print_rows(rows):
    for name, ok, failures in rows:
        print(f"preview gate self-test: {'ok  ' if ok else 'FAIL'} {name}"
              + ("" if ok and not os.environ.get("PREVIEW_GATE_SELF_TEST_VERBOSE") else f": {failures}"))


def self_test(at_once):
    command = [sys.executable, "-B", *(["-I"] if sys.flags.isolated else []), os.path.abspath(__file__), "--self-test-part"]
    results, problems = parts.run(lambda *part: [*command, *(str(x) for x in part)],
                                  [(name, shares) for name, (shares, _) in GROUPS.items()], at_once)
    problems = parts.left_out(*parts.sources(os.path.abspath(__file__))) + problems
    bad = [r for r in results if not r[1]]
    print_rows(results)
    for problem in problems:
        print(f"preview gate self-test: FAIL {problem}")
    print(f"preview gate self-test: {len(results) - len(bad)} of {len(results)} passed"
          + (f"; problems with its parts: {len(problems)}" if problems else ""))
    if problems:
        print(f"preview gate: FAIL (its self-test: problems with its parts: {len(problems)}, the first: {problems[0]})")
    elif bad:
        print(f"preview gate: FAIL (its self-test: {len(bad)} of {len(results)} failed, the first: {bad[0][0]})")
    return 1 if bad or problems else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
