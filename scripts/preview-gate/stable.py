"""The stable mode of the preview gate (ADR 0144 rules 16 and 19; ADR 0121, amendment of 2026-12-10,
items 2, 4, 5 and 7).

Each edition has a mode, from `Edition::is_preview` at the previous release's tag and at the
candidate:

  preview, preview   preview: the rules of preview-gate.py
  preview, stable    the flip: the fields of the stabilization (below) are left out of the comparison
                     for editions 0.3 to 0.5, and every other change or difference of them
                     fails, whatever its entry (ADR 0144, "Conformance"). It holds only for the
                     three together, and at the release that `flip_problem` reads
  stable, stable     stable
  stable, preview    the gate stops: no record allows it

When an edition of G6 is no longer a preview at either revision, the markers of `spec/13 §7` must
name the same editions as `is_preview` at each revision, or the gate stops.

A change or a difference of a stable edition passes only with an entry of one of the four kinds of
rule 19: `soundness-fix`, `security-fix`, `conformance-fix` and `solver`. Every entry has two more
fields, `card`, the number of its lane S card, and `review`, a file under docs/reviews/. The gate
reads the evidence from git objects (`Judge.evidence`):

  - its changelog line stands under a "### Stable editions" heading of the window that names the
    edition (or in a fragment not assembled yet, whose `editions:` names it), cites the issue and
    the card, and says the kind;
  - the review file has one line `verdict: pass` and no other line with that word, one line
    `commit: <40 hex digits>`, and a line `card: una#N` for each card it covers, the entry's among
    them; no other file under docs/reviews/ names that commit beside another verdict;
  - that commit is the second parent of a merge commit on the first-parent history of the candidate,
    and no ancestor of the previous release's tag, and the merge holds what git makes of its two
    parents and nothing else;
  - the entry is in preview-changes.toml at the reviewed commit and not at the merge's first parent;
  - the files of its case or package at the candidate are those of the reviewed commit, but for
    ordinary comments that are no directive, and so are the files that the merge adds to the
    corpus, such as those of a renamed case (for `solver`, the pins of `verification.lock` are);
  - the changelog line is in a fragment of changelog.d/ that the merge's first parent does not have
    and the reviewed commit has, and the fields of that fragment name the edition and the kind. When
    several lines of the window fit the entry, this holds for each.

Git cannot show that a card is lane S, that the review was adversarial, that a fix has the kind it
says, or that a later change of the binary does not alter the same case again: review judges that.

A justified item of a preview edition that holds a package of a stable edition is judged by the root's
edition, and the log names it for review (`Judge.holds`).

`conformance-fix` also keeps the bound of the preview mode, with `ref` a spec rule of both
revisions, and never covers a report whose `tcb` or `out_of_model` grows. That edition 0.3 admits one
only where no result changes is a term of its preview, which ends with it (ADR 0121, amendment of
2026-12-10, item 7).

An internal error of the previous release alone (previous_error.py) is an exception of a preview: an
entry of a stable edition with its fields fails, or stops the gate.

`solver` is one entry for the window, with `case` and `edition` "*" and `ref` the pins that change
(`PINS`), separated by ", ". It covers the differences of stable editions that are of the lock alone:
the report's `lock.solver_version` and `lock.hash`, and those pins in the lock files of a program,
which the previous binary then runs with its lock and the candidate's with the new one. It holds only
when every obligation of every program of the corpus keeps its status, so never beside a program that
ends with an internal error of the previous release alone, which gives no status there. The report names the solver in
`tcb` too, which is not the lock: a new solver version differs there, so this kind does not cover it.

`scripts/changelog-assemble.sh` writes the heading "### Stable editions" for `0.1` and `0.2` alone, so
the commit of the flip changes it too: until then an assembled line of a stable edition is under no
heading that `window` reads, which fails closed.

Not built: the warning U7017 and the justification "retired (ADR 0145)". Either difference fails.

Cost: O(h) for h first-parent commits since the tag, once; two trees of git and one merge per reviewed
commit; the files under docs/reviews/, once; and linear in the documents of the programs that differ.
"""

import collections
import datetime
import json
import os
import re
import shutil
import subprocess
import time
import tomllib

import differential
import previous_error

# The stabilizing release. ADR 0144 rule 1, as item 2 of its amendment of 2026-12-17 reads it: "Editions
# `0.3`, `0.4` and `0.5` become stable at the first release, R0.7.2 or later, whose gated commit is no
# earlier than 2027-02-26 and at which gates G1 to G9 of section B hold (tag by the Owner)." Rule 3:
# "The three editions become stable at one release [...]. A plan that makes only some of them stable
# needs a new record." The gates G1 to G9, the evidence notes and a date that moved (rule 13) are for people.
STABILIZING, NOT_BEFORE = (0, 7, 2), "2027-02-26"
WORKSPACE = "Cargo.toml"
clock = time.time  # the machine's; the self-test sets its own
FROM = (0, 3)  # the editions that ADR 0121 rule 12 and ADR 0144 bind; `0.1` and `0.2` are not compared
KINDS = ("soundness-fix", "security-fix", "conformance-fix", "solver")
WORDS = {kind: kind.replace("-", " ") for kind in KINDS}  # as the `kind:` of a changelog line says it
FIELDS = {"card": int, "review": str}
EVERY = "*"  # the `case` and the `edition` of a `solver` entry
HEADING = "### Stable editions "
REVIEWS = "docs/reviews/"
FRAGMENTS = "changelog.d/"
LOCK = "verification.lock"
PINS = ("solver_version", "encoding_version", "step_budget")
LOCK_FILES = {
    "verification.lock": re.compile(r"^(?:solver_version|encoding_version|step_budget)[ \t]*=.*$", re.MULTILINE),
    "ita.lock": re.compile(r"^  (?:version|encoding|steps) .*$", re.MULTILINE),
}
STABLE_ARM = re.compile(r"((?:Edition::V\d+_\d+\s*\|?\s*)+)=>\s*false")
MANIFEST_EDITION = {  # the edition that each manifest of a package names
    "ita.una": re.compile(r"^[ \t]+edition[ \t]+([0-9]+\.[0-9]+)", re.MULTILINE),
    "una.toml": re.compile(r"""\bedition[ \t]*=[ \t]*["']([0-9]+\.[0-9]+)["']""", re.MULTILINE),
}
# ADR 0144, "Conformance": "Changes to the `preview` values and to `preview_constructs`, and only those, pass
# at the stabilizing release. Any other difference of a `0.3` to `0.5` case at that release fails."
ONLY_THE_FLIP = ("at the stabilizing release only the `preview` values and `preview_constructs` change: any other change of "
                 "editions 0.3 to 0.5 fails, whatever its entry (ADR 0144, \"Conformance\")")
Fragment = collections.namedtuple("Fragment", "line editions kinds")


def fragment(text):
    """A changelog fragment (scripts/changelog-assemble.sh), or None when it is out of shape."""
    lines = text.split("\n")
    if len(lines) != 4 or lines[3] or not lines[1].startswith("editions: ") or not lines[2].startswith("kind: "):
        return None
    return Fragment(lines[0], frozenset(lines[1][len("editions: "):].split(", ")),
                    frozenset(lines[2][len("kind: "):].split(", ")))


def window(base, cand):
    """The changelog lines of the window that stand under a heading of stable editions, each with the
    editions of its heading; a fragment's are those of its `editions:`."""
    old = set(base.text("CHANGELOG.md").splitlines())
    found, editions = [], frozenset()
    for line in cand.text("CHANGELOG.md").splitlines():
        if line.startswith("#"):
            named = re.findall(r"`([0-9]+\.[0-9]+)`", line) if line.startswith(HEADING) else ()
            editions = frozenset(named)
        elif editions and line not in old:
            found.append((line, editions))
    for path in sorted(p for p in cand.blobs if p.startswith(FRAGMENTS)):
        read = fragment(cand.text(path))
        if read is not None:
            found.append((read.line, read.editions))
    return found


def cites(line, number):
    """Whether the line cites this issue of this repository: `#12` is not in `#123`, nor in the
    `#12` of another repository."""
    return re.search(rf"(?<![\w-])(?:una)?#{number}(?![0-9])", line) is not None


def says(text, word):
    """The lines that hold this word, in any form."""
    return [line.rstrip() for line in text.split("\n") if word in line.lower()]


def names_commit(text, commit):
    """Whether a text names this commit, by its hash or by a prefix of 7 digits or more, whatever
    stands beside the digits."""
    return any(commit.startswith(word.lower()) for word in re.findall(r"(?<![0-9A-Fa-f])[0-9A-Fa-f]{7,40}(?![0-9A-Fa-f])", text))


def named(text, word):
    """The lines of a review file that name `word:`, whatever stands before it."""
    start = re.compile(rf"[^0-9A-Za-z]*{word}[^0-9A-Za-z]*:", re.IGNORECASE)
    return [line.rstrip() for line in text.split("\n") if start.match(line)]


def adds(before, after):
    """Whether a value of the report's trust has something that it had not. Only a removal adds
    nothing: a changed number or text counts, and so does a changed item of a list."""
    if after is None or after in ([], {}) or json.dumps(before) == json.dumps(after):
        return False
    if isinstance(before, dict) and isinstance(after, dict):
        return any(adds(before.get(key), value) for key, value in after.items())
    if isinstance(before, list) and isinstance(after, list):
        was, now = (collections.Counter(json.dumps(x, sort_keys=True) for x in side) for side in (before, after))
        return bool(now - was)
    return True


def report_of(outputs):
    """The `una.report` document of a program's outputs, or None when it has none."""
    doc = outputs.get("report", {}).get("output")
    return doc if isinstance(doc, dict) and str(doc.get("schema")).startswith("una.report/") else None


def growth(detail):
    """The keys of the report's trust, `tcb` and `out_of_model`, that grow in a difference; None when
    only the candidate gives a report, so nothing can be compared."""
    before, after = report_of(detail["base"]), report_of(detail["candidate"])
    if after is None:
        return []
    if before is None:
        return None
    return [key for key in ("tcb", "out_of_model") if adds(before.get(key), after.get(key))]


def copied(outputs):
    """The outputs of a program with a report of their own to change."""
    return dict(outputs, report=json.loads(json.dumps(outputs["report"]))) if "report" in outputs else dict(outputs)


def without_flip(before, after):
    """The outputs with the stabilization's fields of the report made equal: `edition.preview`, true
    before and false after, with `edition.preview_constructs`, which must be `[]` after."""
    before, after = copied(before), copied(after)
    old, new = ((report_of(side) or {}).get("edition") for side in (before, after))
    if (isinstance(old, dict) and isinstance(new, dict) and old.get("preview") is True and new.get("preview") is False
            and isinstance(old.get("preview_constructs"), list) and new.get("preview_constructs") == []):
        old["preview"], old["preview_constructs"] = False, []
    return before, after


def without_lock(before, after):
    """The outputs without the two fields of the report that state the lock."""
    before, after = copied(before), copied(after)
    for side in (before, after):
        lock = (report_of(side) or {}).get("lock")
        if isinstance(lock, dict):
            lock.pop("solver_version", None)
            lock.pop("hash", None)
    return before, after


def differing(before, after):
    """The first command whose outputs differ, and where, or None."""
    for command in before:
        if json.dumps(before[command]) != json.dumps(after[command]):
            return command, differential.first_difference(before[command], after[command]) or "/"
    return None


def keeps_obligations(before, after):
    """Whether each obligation that the previous binary gives has the same status with the
    candidate's."""
    def statuses(outputs):
        doc = outputs.get("obligations", {}).get("output") or {}
        return collections.Counter((o.get("id"), o.get("status")) for o in doc.get("obligations") or [])
    return not statuses(before) - statuses(after)


def pins_alone(name, before, after):
    """Whether two versions of a file differ only in the pins of a lock."""
    name = name.rpartition("/")[2]
    if name not in LOCK_FILES or before is None or after is None:
        return False

    def rest(data):
        text = data.decode("utf-8", "surrogateescape")
        if name == "ita.lock":
            # The pins are in the section `solver`, up to the next line at column 1.
            return re.sub(r"(?m)(?<=^solver\n)(?:[ ].*\n)+", lambda m: LOCK_FILES[name].sub("", m.group(0)), text)
        return LOCK_FILES[name].sub("", text)
    return rest(before) == rest(after)


def preview_problem(e, edition):
    """Why an entry of a preview edition is out of place there, or None."""
    if e["kind"] in KINDS and e["kind"] != "conformance-fix":
        return f"edition {edition} is a preview: `{e['kind']}` is a kind of stable editions (ADR 0144 rule 19)"
    if set(FIELDS) & set(e):
        return f"edition {edition} is a preview: `card` and `review` are fields of stable editions, not checked here"
    return None


class Judge:
    """The modes of a window, and the judgment of its entries for editions that are not previews."""

    def __init__(self, gate, base, cand):
        self.gate, self.base, self.cand = gate, base, cand
        self.old, self.new = (self.previews(tree) for tree in (base, cand))
        self.named_stable = {".".join(v) for tree in (base, cand)
                             for arm in STABLE_ARM.findall(gate.IS_PREVIEW.search(tree.text(gate.MANIFEST)).group(1))
                             for v in re.findall(r"V(\d+)_(\d+)", arm)}
        back = sorted(e for e in self.new if self.mode(e) == "back")
        if back:
            raise gate.Unreadable(f"edition {', '.join(back)} is stable at {base.rev} and a preview at the candidate: no "
                                  "record allows it (ADR 0144 rule 16)")
        known = self.old | self.new | self.named_stable
        # The editions compared: those of G6, those that a marker or the code calls a preview, and each
        # later one that the code calls stable, which the gate then serves as ADR 0121's amendment of
        # 2026-12-10 item 4 says ("every stable edition that `main` serves").
        self.scope = (gate.preview_editions(base) | gate.preview_editions(cand) | set(gate.EDITIONS)
                      | {e for e in known if tuple(int(x) for x in e.split(".")) >= FROM})
        self.any = any(self.mode(e) != "preview" for e in gate.EDITIONS)
        for tree, marked in ((base, self.old), (cand, self.new)) if self.any else ():
            if gate.preview_editions(tree) != marked:
                raise gate.Unreadable(
                    f"{tree.rev}: `Edition::is_preview` marks {', '.join(sorted(marked)) or 'no edition'} as a preview, and "
                    f"{gate.SPEC} marks {', '.join(sorted(gate.preview_editions(tree))) or 'none'}")
        problem = self.flip_problem()
        if problem:
            raise gate.Unreadable(problem)
        self.lines = window(base, cand)
        self.merges, self.trees, self.checked, self.reviews = None, {}, {}, None

    def flip_problem(self):
        """Why the window may not end the preview of the editions of G6 that it ends, or None."""
        flipped = {e for e in self.gate.EDITIONS if self.mode(e) == "flip"}
        if not flipped:
            return None
        if flipped != set(self.gate.EDITIONS):
            return (f"edition {', '.join(sorted(flipped))} becomes stable without {', '.join(self.gate.EDITIONS)} together "
                    "(ADR 0144 rule 3)")
        try:
            version = tomllib.loads(self.cand.text(WORKSPACE))["workspace"]["package"]["version"]
        except (tomllib.TOMLDecodeError, KeyError, TypeError):
            version = None
        if not isinstance(version, str) or not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version):
            return f"the candidate's {WORKSPACE} has no `version = \"X.Y.Z\"` of the workspace, so the flip has no release"
        if tuple(int(x) for x in version.split(".")) < STABILIZING:
            return (f"the editions of ADR 0144 become stable at {version}, before "
                    f"{'.'.join(str(x) for x in STABILIZING)} (ADR 0144 rule 1)")
        seconds = int(self.gate.git(self.cand.repo, "show", "-s", "--format=%ct", self.cand.commit))
        day = datetime.datetime.fromtimestamp(seconds, datetime.timezone.utc).date().isoformat()
        if day < NOT_BEFORE:
            return (f"the editions of ADR 0144 become stable at a commit of {day} (UTC), earlier than {NOT_BEFORE} "
                    "(ADR 0144 rule 1, amendment of 2026-12-17)")
        # The committer sets the date, so it is held to the machine's clock and to the flip's own commit.
        if seconds > clock():
            return f"the candidate's commit is of {day} (UTC), later than this machine's clock"
        dates = self.gate.git(self.cand.repo, "log", "--first-parent", "--format=%ct", f"{self.base.commit}..{self.cand.commit}",
                              "--", self.gate.MANIFEST).split()
        if any(int(date) > seconds for date in dates):
            return f"a commit of the window that changes {self.gate.MANIFEST} is later than the candidate's, of {day} (UTC)"
        return None

    def previews(self, tree):
        marked = self.gate.marked_previews(tree)
        if marked is None:
            raise self.gate.Unreadable(f"{tree.rev}: `Edition::is_preview` ({self.gate.MANIFEST}) cannot be read, so no "
                                       "edition has a mode")
        return marked

    def mode(self, edition):
        known = edition in self.gate.EDITIONS or edition in self.named_stable
        if edition in self.new:
            # An edition that the tag does not know yet is a new preview.
            return "preview" if edition in self.old or not known else "back"
        if edition in self.old:
            return "flip"
        # An edition that the code names nowhere keeps the terms of its marker in `spec/13 §7`.
        return "stable" if known else "preview"

    def flips(self, edition):
        """Whether the window makes this edition of ADR 0144 stable."""
        return edition in self.gate.EDITIONS and self.mode(edition) == "flip"

    # --- the evidence -----------------------------------------------------------------------------

    def ancestor(self, commit, of):
        code = subprocess.run(["git", "-C", self.cand.repo, "merge-base", "--is-ancestor", commit, of],
                              capture_output=True).returncode
        if code not in (0, 1):
            raise self.gate.Unreadable(f"git merge-base --is-ancestor {commit} {of}: exit {code}")
        return code == 0

    def merge_of(self, commit):
        """(the merge commit, on the candidate's first-parent history since the tag, whose second
        parent is this commit, and its first parent); None when there is none."""
        if self.merges is None:
            out = self.gate.git(self.cand.repo, "rev-list", "--first-parent", "--parents", self.cand.commit,
                                "^" + self.base.commit).decode()
            commits = [line.split() for line in out.splitlines()]
            self.merges = {c[2]: (c[0], c[1]) for c in commits if len(c) == 3}
        return self.merges.get(commit)

    def clean(self, merge, before, head):
        """Whether the merge commit has the tree that git makes of its two parents: no conflict
        solved by hand, and no change that neither parent has."""
        # The renames are git's default, whatever the configuration of the machine says, and the attributes are
        # those of the empty tree, not of the files checked out, which can name another way to merge. A git
        # older than 2.41 has no `--attr-source`: it ends with another code, which stops the gate.
        empty = self.gate.git(self.cand.repo, "hash-object", "-t", "tree", "--stdin", data=b"").decode().strip()
        run = subprocess.run(["git", "-C", self.cand.repo, f"--attr-source={empty}", "-c", "merge.renames=true",
                              "-c", "merge.directoryRenames=conflict",
                              "merge-tree", "--write-tree", before, head], capture_output=True, text=True)
        if run.returncode not in (0, 1):
            raise self.gate.Unreadable(f"git merge-tree --write-tree {before} {head}: {run.stderr.strip()}")
        made = self.gate.git(self.cand.repo, "rev-parse", merge + "^{tree}").decode().strip()
        return run.returncode == 0 and run.stdout.split("\n")[0] == made

    def disputed(self, review, commit):
        """The other file under docs/reviews/ that names the commit and has a line with the word
        "verdict" that is not `verdict: pass`, or None."""
        if self.reviews is None:
            found = self.cand.read_many([p for p in self.cand.blobs if p.startswith(REVIEWS)])
            self.reviews = {p: data.decode("utf-8", "replace") for p, data in sorted(found.items())}
        return next((p for p, text in self.reviews.items() if p != review and names_commit(p + "\n" + text, commit)
                     and set(says(text, "verdict")) - {"verdict: pass"}), None)

    def moved(self, case, before, head):
        """The first file of a case or a package, or of those that the merge adds to the corpus (a
        renamed case is one), that is not at the candidate what it is at the reviewed commit, or None.
        An ordinary comment of a `.una` file may differ (B2), a directive may not."""
        corpus = (self.gate.CONFORMANCE + "/", *(prefix + "/" for _, prefix, _ in differential.PACKAGE_SOURCES))
        roots = (f"{self.gate.CONFORMANCE}/{case}", case)

        def files(tree):
            return {p: blob for p, blob in tree.blobs.items() if p in roots or p.startswith(tuple(r + "/" for r in roots))
                    or p in added}

        def read(tree, path):
            data = tree.read(path)
            return self.gate.source(data), self.gate.directives(data, path)
        added = {p for p in head.blobs if p.startswith(corpus) and p not in before.blobs and p != self.gate.CHANGES}
        old, new = files(head), files(self.cand)
        for path in sorted(old.keys() | new.keys()):
            if old.get(path) == new.get(path):
                continue
            if path not in old or path not in new or not path.endswith(".una") or read(head, path) != read(self.cand, path):
                return path
        return None

    def tree(self, commit):
        if commit not in self.trees:
            self.trees[commit] = self.gate.Tree(self.cand.repo, commit)
        return self.trees[commit]

    def arrives(self, line, e, editions, before, head):
        """Whether the merge of `head` into `before` brings the line, in a fragment of its own."""
        files = ["CHANGELOG.md"] + [p for p in before.blobs if p.startswith(FRAGMENTS)]
        if any(line in (before.text(p, required=False) or "").splitlines() for p in files):
            return False
        for path in (p for p in head.blobs if p.startswith(FRAGMENTS) and p not in before.blobs):
            read = fragment(head.text(path))
            if read and read.line == line and editions <= read.editions and WORDS[e["kind"]] in read.kinds:
                return True
        return False

    def evidence(self, e, editions):
        """(why the evidence of rule 19 does not hold for the entry, or None; the changelog lines that
        it holds for)."""
        key = (json.dumps(e, sort_keys=True), tuple(sorted(editions)))
        if key not in self.checked:
            self.checked[key] = self.read_evidence(e, frozenset(editions))
        return self.checked[key]

    def read_evidence(self, e, editions):
        kind, gate = e["kind"], self.gate
        names = ", ".join(f"`{x}`" for x in sorted(editions))
        lines = [line for line, under in self.lines if editions <= under and cites(line, e["issue"])
                 and gate.says_kind(line, WORDS[kind]) and (kind != "conformance-fix" or gate.names_rule(line, e["ref"]))]
        if not lines:
            return (f"no changelog line of the window under \"{HEADING}...\" for {names} cites #{e['issue']} and says "
                    f"`kind:` {WORDS[kind]}" + (f" and the spec rule {e['ref']}" if kind == "conformance-fix" else "")), []
        if e.get("card", 0) <= 0 or not e.get("review"):
            return "it names no lane S card and review file (`card` and `review`, ADR 0144 rule 19)", []
        lines = [line for line in lines if cites(line, e["card"])]
        if not lines:
            return f"its changelog line does not cite its card, #{e['card']}", []
        review = e["review"]
        if not review.startswith(REVIEWS) or review not in self.cand.blobs or review in self.cand.odd:
            return f"the candidate has no review file {review} under {REVIEWS}", []
        text = self.cand.text(review)
        verdicts, commits, cards = says(text, "verdict"), named(text, "commit"), named(text, "card")
        if verdicts != ["verdict: pass"]:
            return f"{review} has not exactly one verdict line, `verdict: pass`, and no other line with that word, but {verdicts}", []
        if len(commits) != 1 or not re.fullmatch(r"commit: [0-9a-f]{40}", commits[0]):
            return f"{review} has not exactly one line `commit: <40 hex digits>`, but {commits}", []
        if not all(re.fullmatch(r"card: una#[1-9][0-9]*", card) for card in cards):
            return f"{review} has a card line that is not `card: una#N`: {cards}", []
        if f"card: una#{e['card']}" not in cards:
            return f"{review} does not cover the card una#{e['card']}, but {cards}", []
        commit = commits[0][len("commit: "):]
        if subprocess.run(["git", "-C", self.cand.repo, "cat-file", "-e", commit + "^{commit}"],
                          capture_output=True).returncode != 0:
            return f"the commit {commit} of {review} is not in the repository", []
        if self.ancestor(commit, self.base.commit):
            return f"the commit {commit} of {review} is in {self.base.rev} already: a review of an older fix", []
        merge = self.merge_of(commit)
        if merge is None:
            return (f"the commit {commit} of {review} is not a merged head: no merge commit on the candidate's first-parent "
                    f"history since {self.base.rev} has it as second parent"), []
        merge, before = merge
        if not self.clean(merge, before, commit):
            return (f"the merge {merge} of {commit} is not what git makes of its two parents, so it holds a change that "
                    f"{review} did not see"), []
        other = self.disputed(review, commit)
        if other:
            return f"{other} names the commit {commit} too, with a verdict that is not `verdict: pass`", []
        before, head = self.tree(before), self.tree(commit)
        # Two fixes of one card cannot share a review: each line that fits the entry comes with this head.
        other = [line for line in lines if not self.arrives(line, e, editions, before, head)]
        if other:
            return (f"the commit {commit} of {review} is not the head of this fix: its merge brings no fragment of "
                    f"{FRAGMENTS} for {names}, of kind {WORDS[kind]}, with the entry's changelog line {other[0][:80]!r}"), []
        # A later commit cannot use the review for an entry, a case or a lock that it did not see.
        entry = tuple(sorted(e.items()))
        if entry in gate.justifications(before, before.rev) or entry not in gate.justifications(head, head.rev):
            return f"the reviewed commit {commit} does not add this entry to {gate.CHANGES}, so {review} did not see it", []
        moved = self.moved(e["case"], before, head) if kind != "solver" else LOCK if self.locked(head) != self.locked(self.cand) else None
        if moved:
            return f"{moved} is not at the candidate what it is at the reviewed commit {commit}: {review} did not see it", []
        return None, lines

    def locked(self, tree):
        """The repository's `verification.lock`."""
        try:
            return tomllib.loads(tree.text(LOCK))
        except tomllib.TOMLDecodeError as error:
            raise self.gate.Unreadable(f"{tree.rev}: {LOCK}: {error}") from None

    def holds(self, edition, sides):
        """The stable editions of the packages inside an item of a preview edition; none for an item
        that is judged as stable. `sides` are pairs (names of its files, how to read one)."""
        if self.mode(edition) != "preview":
            return []
        found = set()
        for names, read in sides:
            for name in names:
                line = MANIFEST_EDITION.get(name.rpartition("/")[2])
                if line:
                    found |= set(line.findall((read(name) or b"").decode("utf-8", "replace")))
        return sorted(e for e in found & self.scope if self.mode(e) != "preview")

    # --- the entries ------------------------------------------------------------------------------

    def common(self, e, edition, spec_problems):
        """What an entry of a case or a program must hold at both stages: (problem, its lines)."""
        if self.flips(edition):
            return ONLY_THE_FLIP, []
        if e["kind"] not in KINDS:
            return (f"edition {edition} is not a preview at both revisions: a stable edition has no `{e['kind']}`, only "
                    f"{', '.join(KINDS)} (ADR 0144 rule 19)"), []
        if previous_error.FIELD in e:
            return f"edition {edition} is no preview, and only a preview has this exception: `{previous_error.FIELD}`", []
        if e["kind"] == "conformance-fix" and spec_problems.get(e["ref"]):
            return spec_problems[e["ref"]], []
        return self.evidence(e, {edition})

    def change(self, e, edition, was, now, spec_problems, gained):
        """Why an entry does not justify a change of stage 1 in this edition, or None."""
        problem, lines = self.common(e, edition, spec_problems)
        if problem or e["kind"] != "conformance-fix":
            return problem
        if now is None:
            return "a conformance fix of a deleted case, or of one moved to another edition, cannot be held to its bound"
        refused = self.gate.refused
        return self.gate.bound(refused(was.expect) and not refused(now.expect), gained, lines)

    def difference(self, e, edition, detail, spec_problems, gained):
        """(why an entry does not justify a difference of stage 2 in this edition, or None; notes)."""
        problem, lines = self.common(e, edition, spec_problems)
        if problem:
            return problem, []
        grown = growth(detail)
        notes = [] if grown == [] else [
            "only the candidate gives a report, so growth of its trust cannot be compared: for review" if grown is None else
            f"the report's {' and '.join(grown)} grow: review checks that an accepted record states it for this edition"]
        if e["kind"] != "conformance-fix":
            return None, notes
        if grown:
            return (f"the report's {' and '.join(grown)} grow, which only a security or soundness fix may do (ADR 0121, "
                    "amendment of 2026-12-10, item 5 (c))"), []
        codes = self.gate.check_codes
        return self.gate.bound(bool(codes(detail, "base")) and not codes(detail, "candidate"), gained, lines), notes

    def settle(self, found, log):
        """The differences of stage 2 without the fields of the stabilization, and the programs whose
        missing run (#3389) a difference would hide: (differences, incomplete)."""
        kept, incomplete, flipped = [], [], 0
        for program, detail in found:
            mode = self.mode(program.edition)
            if mode == "preview":
                kept.append((program, detail))
                continue
            if program.unrun and any(detail[s]["check"]["exit"] == 0 for s in ("base", "candidate")):
                incomplete.append((program, program.unrun))
            if self.flips(program.edition):
                before, after = without_flip(detail["base"], detail["candidate"])
                flipped += before != detail["base"]
                where = differing(before, after)
                if where is None:
                    continue
                detail = dict(detail, base=before, candidate=after, command=where[0], at=where[1])
            kept.append((program, detail))
        if flipped:
            log.append(f"stabilization (ADR 0144): `edition.preview` and `edition.preview_constructs` left out of the report "
                       f"of {flipped} programs")
        return kept, incomplete

    # --- the solver entry -------------------------------------------------------------------------

    def solver(self, e, used, changes, differences, contents, log):
        """Judges the `solver` entry of the window. Takes the changes and the differences that it
        justifies out of the two tables, and returns why it does not hold, or None."""
        editions = {x for x in self.scope if self.mode(x) != "preview"}
        if not editions:
            return "every edition is a preview: `solver` is a kind of stable editions"
        if any(self.flips(x) for x in editions):
            return ONLY_THE_FLIP
        problem, _ = self.evidence(e, editions)
        problem = problem or self.pins(e)
        if problem:
            return problem
        pairs = {key: self.pair(found, contents) for key, found in differences.items()}
        for key, found in sorted(differences.items()):
            if any(program.previous is not None for program, _ in found):
                return (f"the previous release alone ends with an internal error on {key[0]} (edition {key[1]}), so it gives "
                        "no obligation there whose status could stay")
            for before, after in [pairs[key]] if pairs[key] else [(d["base"], d["candidate"]) for _, d in found]:
                if not keeps_obligations(before, after):
                    return f"an obligation of {key[0]} (edition {key[1]}) does not keep its status"

        def covered(key, found):
            return all(differing(*without_lock(before, after)) is None for before, after in (
                [pairs[key]] if pairs[key] else [(d["base"], d["candidate"]) for _, d in found]))
        stable = [key for key in differences if key not in used and self.mode(key[1]) != "preview"]
        programs = [key for key in stable if covered(key, differences[key])]
        cases = [key for key, (_, was, now) in changes.items() if key not in used and self.mode(key[1]) != "preview"
                 and self.lock_alone(was, now)]
        if not programs and not cases:
            return "it covers no change and no difference"
        for table, keys in ((differences, programs), (changes, cases)):
            for key in keys:
                del table[key]
        log.append(f"  justified: solver {e['ref']!r} (#{e['issue']}): {len(cases)} cases and {len(programs)} programs that "
                   "differ in the lock alone; every obligation of the corpus keeps its status")
        return None

    def pins(self, e):
        """Why `ref` is not the list of the pins that the window changes in the repository's lock."""
        locks = self.locked(self.base), self.locked(self.cand)
        changed = sorted(k for k in set(locks[0]) | set(locks[1]) if locks[0].get(k) != locks[1].get(k))
        if not changed or set(changed) - set(PINS) or sorted(e["ref"].split(", ")) != changed:
            return (f"`ref` is not the list of the pins that change in {LOCK} ({', '.join(changed) or 'none'}), each one of "
                    f"{', '.join(PINS)}")
        return None

    def pair(self, found, contents):
        """The outputs to compare for a program whose two versions differ in the pins of its lock
        alone: the previous binary's on the previous version, and the candidate's on its own. None
        for any other program."""
        by_revision = {program.revision: (program, detail) for program, detail in found}
        if len(found) != 2 or set(by_revision) != {"base", "candidate"}:
            return None
        (old, before), (new, after) = by_revision["base"], by_revision["candidate"]
        a, b = dict(old.files), dict(new.files)

        def read(tree, program, name, blob):
            return contents[blob] if blob in contents else tree.read(f"{program.path}/{name}")
        if a.keys() != b.keys() or not all(a[n] == b[n] or pins_alone(n, read(self.base, old, n, a[n]),
                                                                      read(self.cand, new, n, b[n])) for n in a):
            return None
        outputs = before["base"], after["candidate"]
        return without_flip(*outputs) if self.flips(new.edition) else outputs

    def lock_alone(self, was, now):
        """Whether a change of stage 1 is of the pins of the case's locks alone."""
        if now is None or was.expect != now.expect:
            return False
        a, b = dict(was.files), dict(now.files)
        path = self.gate.file_path
        return a.keys() == b.keys() and all(
            a[n] == b[n] or pins_alone(n, self.base.read(path(was, n)), self.cand.read(path(now, n))) for n in a)


def self_test(fixture):
    """The conformance of ADR 0144 for the stable mode (its list "The `preview` gate in stable mode"
    and "The flip at the stabilizing release"), on the repository of fixture.py."""
    f, gate = fixture, fixture.gate
    stable, preview = "v0.7.2", "v0.7.1"  # the tags of a repository after the flip, and before it
    later = "v0.7.3"  # one where edition 0.6 is stable too
    solver_lock = 'encoding_version = "una-smt-1"\nsolver = "z3"\nsolver_version = "5.1.0"\nstep_budget = 5\nrandom_seed = 0\n'
    package_lock = 'lock 1\n\nsolver\n  encoding "una-smt-1"\n  name "z3"\n  version "5.1.0"\n  steps 5\n  seed 0\n'
    locked = f"{gate.CONFORMANCE}/types/l/ita.lock"
    review_file = REVIEWS + "7.md"

    def previews(marked, code=None):
        """Makes these editions, and no other, previews in the specification and in the code."""
        with open(f"{f.repo}/{gate.SPEC}", encoding="utf-8") as file:
            text = re.sub(r"\*\*Edition `[0-9.]+` is a preview\*\* \.\.\.\n", "", file.read())
        head = "## 7. Editions\n\n"
        assert text.startswith(head)
        f.write(gate.SPEC, head + "".join(f"**Edition `{e}` is a preview** ...\n" for e in marked) + text[len(head):])
        code = marked if code is None else code

        def arm(editions, value):
            names = " | ".join("Edition::V" + e.replace(".", "_") for e in editions)
            return f"            {names} => {value},\n" if editions else ""
        f.write(gate.MANIFEST, "impl Edition {\n    pub fn is_preview(self) -> bool {\n        match self {\n"
                + arm([f"0.{n}" for n in range(1, 7) if f"0.{n}" not in code], "false") + arm(code, "true")
                + "        }\n    }\n}\n")

    def commit(message):
        f.git("add", "-A")
        f.git("commit", "-q", "--allow-empty", "-m", message)
        return f.git("rev-parse", "HEAD").strip()

    def release(version):
        f.write(WORKSPACE, f'[workspace.package]\nversion = "{version}"\n')
    global clock
    machine, clock = clock, lambda: 1803628800  # 2027-02-26T08:00:00 (UTC)
    f.env["GIT_COMMITTER_DATE"] = f"{NOT_BEFORE}T00:00:00+00:00"
    f.git("checkout", "-q", "-f", "-B", "s", "v0.5.7")
    f.git("clean", "-q", "-fdx")
    for name, edition in (("s", "0.4"), ("o", "0.3"), ("p", "0.6"), ("l", "0.5"), ("d", "0.5"), ("m", "0.6")):
        f.case(f"types/{name}", edition=edition, expect=["error U2001 at src/main.una:9:3"], body=f.BODY)
    for name in ("d", "m"):
        f.write(f"{gate.CONFORMANCE}/types/{name}/deps/util/ita.una", "ita util\n  version 0.1.0\n  edition 0.4\n")
        f.write(f"{gate.CONFORMANCE}/types/{name}/deps/util/src/util.una", "module util\n")
    f.write(locked, package_lock)
    f.write(LOCK, solver_lock)
    release("0.7.1")
    commit("previews")
    f.git("tag", preview)
    previews(["0.6"])
    f.write(FRAGMENTS + "1-old.md", "- **old** (#1; kind: security fix)\neditions: 0.4\nkind: security fix\n")
    old_head = commit("stable")
    f.git("tag", stable)
    previews([])
    commit("0.6 is stable")
    f.git("tag", later)
    inside = []  # the edits that a fix makes too

    def land(files, how="merge", also=None):
        """Commits files on a branch and lands it on the candidate's branch; returns its head."""
        f.git("checkout", "-q", "-B", "fix")
        for path, text in files.items():
            f.write(path, text)
        for edit in inside + ([also] if also else []):
            edit()
        head = commit("fix")
        f.git("checkout", "-q", "s")
        if how == "by hand":
            f.write("crates/y.rs", "main\n")
            commit("another change")
            f.git("merge", "-q", "--no-ff", "--no-commit", "-X", "ours", "fix")
            f.write("crates/y.rs", "main\nbranch\n")
            commit("merge")
            f.write(".gitattributes", "*.rs merge=union\n")
            return head
        if how == "edited":
            f.git("merge", "-q", "--no-ff", "--no-commit", "fix")
            f.write("crates/x.rs", "// in neither parent\n")
            commit("merge")
            return head
        f.git("merge", "-q", *{"merge": ("--no-ff", "-m", "merge"), "squash": ("--squash",), "ff": ("--ff-only",)}[how], "fix")
        if how == "squash":
            commit("squash")
        return head

    def reviewed(head, cards=(7,), verdict="verdict: pass", more=""):
        return f"# A review\n\n{verdict}\ncommit: {head}\n" + "".join(f"card: una#{n}\n" for n in cards) + more

    def entries():
        with open(f"{f.repo}/{gate.CHANGES}", encoding="utf-8") as file:
            return file.read()

    def entry(case, edition, kind, ref, issue, card, review, **given):
        fields = {"case": case, "edition": edition, "kind": kind, "ref": ref, "issue": issue, "card": card, "review": review, **given}
        return "\n[[change]]\n" + "".join(f"{k} = {json.dumps(v, ensure_ascii=False)}\n" for k, v in fields.items() if v is not None)

    def fix(kind="security-fix", case="types/s", edition="0.4", ref="-", issue=7, card=7, cited=None, says=None, fields=None,
            under=None, files=None, how="merge", then=None, name="7-s.md", review=review_file, also=None, given=None, **more):
        """A fix that lands with its entry, its fragment and the edits of `also`, then its review file;
        `then` is given the merged head, and `given` are more fields of the entry."""
        line = f"- **x** ({cited or f'#{issue}'}, `{ref}`; kind: {says or WORDS.get(kind, kind)})"

        def edits():
            kinds = fields or WORDS.get(kind, "stricter")
            head = land(dict({FRAGMENTS + name: f"{line}\neditions: {under or edition}\nkind: {kinds}\n",
                              gate.CHANGES: entries() + entry(case, edition, kind, ref, issue, card, review, **given or {})}, **files or {}), how, also)
            f.write(review_file, reviewed(head, **more))
            if then:
                then(head)
        return edits

    def assembled(heading, line="- **x** (#7, `-`; kind: security fix)"):
        """The release's assembly of the changelog, after the merge."""
        def then(_head):
            f.remove_file(FRAGMENTS + "7-s.md")
            f.write("CHANGELOG.md", f"# Changelog\n\n## v0.7.3\n\n### {heading}\n\n{line}\n")
        return then

    def report(**fields):
        return dict({"schema": "una.report/3", "native": {"linker": "x"}}, **fields)

    def differs(key="s", **fields):
        return {key: {"report": {"old": report(), "new": report(**(fields or {"proven": 1}))}}}

    def check(name, verdict, documents, edits=lambda: None, want=None, base=stable, stages=2, unwanted=None):
        documents = {"--version": "editions: 0.3, 0.4, 0.5, 0.6", **documents}
        f.scenario("stable: " + name, verdict, documents, lambda: (f.git("reset", "-q", "--hard", base), edits()), want, unwanted,
                   base=base, stages=stages)

    def now(column=5, body=f.BODY):
        f.case("types/s", edition="0.4", expect=[f"error U2001 at src/main.una:9:{column}"], body=body)

    def proof(name, verdict, edits, want=None):
        """A check of the evidence, on a case that the fix changes, at stage 1 alone."""
        def changed():
            inside.append(now)
            try:
                edits()
            finally:
                inside.clear()
        check(name, verdict, {}, changed, want, stages=1)
    one, rule = differs(), "spec/29 §5 rule 1"

    # The list of ADR 0144, "Conformance".
    check("a window with no difference passes", "PASS", {}, want="modes: 0.3: stable, 0.4: stable, 0.5: stable, 0.6: preview")
    check("a difference with no entry fails", "FAIL", one, want="no justification in")
    check("1: a `stricter` entry fails", "FAIL", one, fix("stricter", card=None, review=None), "a stable edition has no `stricter`")
    for kind in ("fix", "u7007", "unsettled", "addition", "moved-error", "reformat", "looser"):
        proof(f"a `{kind}` entry fails", "FAIL", fix(kind, card=None, review=None), f"a stable edition has no `{kind}`")
    check("2: a soundness fix with no card fails", "FAIL", one, fix("soundness-fix", card=None), "names no lane S card")
    proof("a security fix with no review file fails", "FAIL", fix(review=None), "names no lane S card and review")
    proof("a security fix whose card is 0 fails", "FAIL", fix(card=0), "names no lane S card")
    check("3: a review with another verdict fails", "FAIL", one, fix("soundness-fix", verdict="verdict: fail"),
          "exactly one verdict line")
    check("3: a review that names another commit fails", "FAIL", one,
          fix("soundness-fix", then=lambda _: f.write(review_file, reviewed("1" * 40))), "is not in the repository")
    check("4: a security fix with its card and a pass on the merged head passes", "PASS", one, fix(),
          "justified: tests/conformance/types/s")
    check("a soundness fix with the same evidence passes", "PASS", one, fix("soundness-fix"))
    check("5: a conformance fix with the same evidence and a rule passes", "PASS", one, fix("conformance-fix", ref=rule))
    check("6: a conformance fix with no evidence fails", "FAIL", one, fix("conformance-fix", ref=rule, card=None, review=None),
          "names no lane S card")

    def changed(old, new):
        return f.write(LOCK, solver_lock.replace(old, new))

    def solve(ref="step_budget", old="step_budget = 5", new="step_budget = 6", relock=True, **more):
        files = {LOCK: solver_lock.replace(old, new)}
        if relock:
            files[locked] = package_lock.replace("steps 5", "steps 6")
        return fix("solver", EVERY, EVERY, **dict({"ref": ref, "under": "0.3, 0.4, 0.5", "files": files}, **more))

    def locks(**more):
        """Both binaries' documents when each refuses another lock than its own (U5003)."""
        found = {"--steps": {"old": "5", "new": "6"}}
        for key, extra in dict({"s": {}, "l": {}}, **more).items():
            old, new = ({"solver_version": "5.1.0", "hash": x} for x in "ab")
            found[key] = {"report": {"old": report(lock=old), "new": report(lock=new, **extra.pop("report", {}))}, **extra}
        return found

    def proofs(status):
        return {"schema": "una.obligations/1", "obligations": [{"id": "o1", "status": status}]}
    broken = {"obligations": {"old": proofs("proven"), "new": proofs("refuted")}}
    check("7: `solver` passes when every status stays and only the lock differs", "PASS", locks(), solve(),
          "1 cases and 2 programs that differ in the lock alone")
    check("8: `solver` fails when one status changes", "FAIL", locks(s=dict(broken)), solve(), "does not keep its status")
    check("`solver` fails when a status changes in a program whose lock is rewritten", "FAIL", locks(l=dict(broken)), solve(),
          "types/l (edition 0.5) does not keep its status")
    check("`solver` fails when a status changes in a preview edition", "FAIL", dict(locks(), p=dict(broken)), solve(),
          "types/p (edition 0.6) does not keep its status")
    check("`solver` does not cover another difference", "FAIL", locks(s={"report": {"proven": 1}}), solve(),
          "types/s (both, edition 0.4): `una report` differs")
    check("`solver` does not cover the solver that `tcb` names", "FAIL", locks(s={"report": {"tcb": {"solver": "z3 5.2.0"}}}),
          solve(), "types/s (both, edition 0.4): `una report` differs")
    check("`solver` does not cover a lock that nobody rewrote", "FAIL", locks(), solve(relock=False),
          "types/l (both, edition 0.5)")
    check("`solver` does not cover another change of a lock file", "FAIL", locks(),
          solve(then=lambda _: f.write(locked, package_lock.replace("steps 5", "steps 6").replace("seed 0", "seed 1"))),
          "types/l (edition 0.5, source edited): no justification")
    check("`solver` with no evidence fails", "FAIL", locks(), solve(card=None, review=None), "names no lane S card")
    check("`solver` whose fragment does not name every stable edition fails", "FAIL", locks(), solve(under="0.4, 0.5"),
          "for `0.3`, `0.4`, `0.5`")
    check("`solver` whose `ref` is another pin fails", "FAIL", locks(), solve("solver_version"), "is not the list of the pins")
    check("`solver` with a change of another field of the lock fails", "FAIL", locks(),
          solve(also=lambda: changed("random_seed = 0", "random_seed = 1")), "is not the list of the pins")
    check("`solver` that covers nothing fails", "FAIL", {}, solve(relock=False), "covers no change and no difference")
    check("two `solver` entries fail", "FAIL", locks(), solve(then=lambda _: f.write(gate.CHANGES, entries() + entry(
        EVERY, EVERY, "solver", "step_budget", 8, 7, review_file))), "two `solver` entries")
    check("`solver` for one case stops the gate", "UNREADABLE", locks(), solve(then=lambda _: f.write(
        gate.CHANGES, entries() + entry("types/s", "0.4", "solver", "step_budget", 8, 7, review_file))), "is not {case")
    check("another kind for every case stops the gate", "UNREADABLE", one, fix("security-fix", EVERY, EVERY), "is not {case")
    check("`solver` in a window of previews fails", "FAIL", locks(), solve(), "every edition is a preview", preview)
    check("9: a preview difference beside stable editions passes under the preview rules", "PASS", differs("p"), lambda: f.entry(
        "types/p", "0.6", kind="fix", ref="-", line="soundness fix"), "modes: 0.3: stable")

    def warned(at, code="U7017", file="ita.una"):
        found = f.errors(f"{code} {at}", exit=0, file=file)
        found["doc"]["diagnostics"][0]["severity"] = "warning"
        return found
    check("10: U7017 at the `edition` line fails", "FAIL", {"s": {"check": {"new": warned("3:3")}}}, want="`una check` differs")
    check("11: U7017 at a dependency's `edition` line fails", "FAIL",
          {"d": {"check": {"new": warned("3:3", file="deps/util/ita.una")}}}, want="types/d (both, edition 0.5): `una check` differs")
    check("11: U7017 anywhere else fails", "FAIL", {"s": {"check": {"new": warned("1:1", file="src/main.una")}}},
          want="`una check` differs")
    check("11: U7017 on a run's output fails", "FAIL", {"": {"run": {"new": {
        "schema": "una.run/1", "status": "ok", "output": ["U7017"], "trace": []}}}}, want="`una run` differs")
    check("11: U7017 in the report fails", "FAIL", differs(warnings=["U7017"]), want="`una report` differs")
    gone = "no justification in"
    for name, path in (("holds 0.3", "types/o"), ("holds 0.4", "types/s"), ("holds a dependency of 0.4", "types/d")):
        check(f"12: the deletion of a case that {name} fails", "FAIL", {}, lambda p=path: f.remove(f"{gate.CONFORMANCE}/{p}"), gone)
    check("12: another change of one fails", "FAIL", {}, lambda: f.case("types/s", edition="0.4", expect=["ok"], body=f.BODY), gone)
    check("12: an entry that says it is retired stops the gate", "UNREADABLE", {}, lambda: (
        f.remove(f"{gate.CONFORMANCE}/types/s"), f.write(gate.CHANGES, entries() + entry(
            "types/s", "0.4", "retired (ADR 0145)", "-", 7, None, None))), "is not {case")

    # The flip.
    def edition(preview, constructs, **more):
        return report(edition={"name": "0.4", "preview": preview, "preview_constructs": constructs}, **more)

    def flips(old=(True, ["for ever"]), new=(False, []), key="s", **more):
        return {key: {"report": {"old": edition(*old), "new": edition(*new, **more)}}}

    def flip(then=lambda: None, marked=("0.6",), version="0.7.2"):
        return lambda: (previews(list(marked)), release(version), then())
    left = "left out of the report of 1 programs"
    check("13: the fields of the flip pass at the stabilizing release", "PASS", flips(), flip(), left, preview)
    check("the log gives the mode of the flip", "PASS", flips(), flip(), "0.4: flip", preview)
    check("13: another difference beside them fails", "FAIL", flips(proven=1), flip(), "differs at /output (keys)", preview)
    check("13: another difference there fails with the evidence of a stable edition too", "FAIL", flips(proven=1),
          flip(fix()), "whatever its entry", preview)
    check("13: a changed case there fails with that evidence too", "FAIL", {}, flip(fix(also=lambda: now())),
          "types/s (edition 0.4, changed): security-fix '-' (#7): at the stabilizing release only", preview, 1)
    check("13: a `solver` entry there fails", "FAIL", locks(), flip(solve()),
          "solver 'step_budget' (#7): at the stabilizing release only", preview)
    check("a preview edition keeps its rules there", "PASS", dict(flips(), **differs("p")), flip(lambda: f.entry(
        "types/p", "0.6", kind="fix", ref="-", line="soundness fix")), left, preview)
    check("13: a `stricter` entry there fails", "FAIL", flips(proven=1), flip(lambda: f.entry(
        "types/s", "0.4", kind="stricter", ref="-")), "whatever its entry", preview)
    check("13: a changed case there fails", "FAIL", {}, flip(lambda: f.case(
        "types/s", edition="0.4", expect=["ok"], body=f.BODY)), gone, preview)
    check("an entry for a program that differs only by the flip names no difference", "FAIL", flips(), flip(fix()),
          "names no change", preview)
    check("the flip with constructs that stay fails", "FAIL", flips(new=(False, ["for ever"])), flip(),
          "differs at /output/edition/preview", preview)
    check("the fields of the flip fail after it", "FAIL", flips(), want="differs at /output/edition/preview")
    check("the fields of the flip fail before it", "FAIL", flips(), want="differs at /output/edition/preview", base=preview)
    check("the fields the other way fail at the flip", "FAIL", flips((False, []), (True, [])), flip(),
          "differs at /output/edition/preview", preview)
    check("constructs that change alone fail at the flip", "FAIL", flips((True, ["for ever"]), (True, [])), flip(),
          "differs at /output/edition/preview_constructs", preview)
    check("the fields fail in edition 0.6, which ADR 0144 does not name", "FAIL", flips(key="p"), flip(marked=()),
          "types/p (both, edition 0.6): `una report` differs at /output/edition/preview", preview)
    fourth = "ita x\n  version 0.1.0\n  edition 0.5\n\nrun\n  entry m\n  grants\n    serve \"http://127.0.0.1:1\"\n"

    def serves():
        f.write("examples/fourth/ita.una", fourth)
        f.write("examples/fourth/src/main.una", "-- key: fourth\nmodule m\n")
    check("a missing run is not hidden by the flip", "INCOMPLETE", flips(key="fourth"), flip(serves), "it serves", preview)
    check("a missing run is not hidden by a justified difference", "INCOMPLETE", differs("fourth"),
          fix(case="examples/fourth", edition="0.5", also=serves), "it serves")
    alone = ("0.4", "0.5", "0.6")
    check("the flip of one edition alone stops the gate", "UNREADABLE", {}, flip(marked=alone),
          "edition 0.3 becomes stable without 0.3, 0.4, 0.5 together", preview)
    check("the flip before the release of ADR 0144 stops the gate", "UNREADABLE", {}, flip(version="0.7.1"),
          "become stable at 0.7.1, before 0.7.2", preview)
    check("the flip at a later release passes", "PASS", flips(), flip(version="0.10.0"), left, preview)
    check("the flip with no version of the workspace stops the gate", "UNREADABLE", {}, flip(version="next"),
          "so the flip has no release", preview)
    day = f.env["GIT_COMMITTER_DATE"]
    f.env["GIT_COMMITTER_DATE"] = f"{NOT_BEFORE}T00:30:00+02:00"
    check("the flip at a commit before the earliest date stops the gate", "UNREADABLE", {}, flip(),
          "at a commit of 2027-02-25 (UTC)", preview)
    f.env["GIT_COMMITTER_DATE"] = f"{NOT_BEFORE}T09:00:00+00:00"
    check("the flip at a commit later than the machine's clock stops the gate", "UNREADABLE", {}, flip(),
          "later than this machine's clock", preview)

    def early_candidate():
        """The flip in a commit of 07:00, and the candidate, one later, in one of 00:00."""
        flip()()
        f.env["GIT_COMMITTER_DATE"] = f"{NOT_BEFORE}T07:00:00+00:00"
        commit("the flip")
        f.env["GIT_COMMITTER_DATE"] = day
    check("the flip in a commit later than the candidate's stops the gate", "UNREADABLE", {}, early_candidate,
          "is later than the candidate's", preview)
    f.env["GIT_COMMITTER_DATE"] = day

    # Edition 0.6 once it is stable, and packages of two editions.
    check("a later edition that is stable at both revisions is compared", "FAIL", differs("p"),
          want="types/p (both, edition 0.6): `una report` differs", base=later)
    check("the log gives its mode", "PASS", {}, want="0.6: stable", base=later)
    check("a `solver` fragment that does not name it fails", "FAIL", locks(), solve(), "for `0.3`, `0.4`, `0.5`, `0.6`", later)

    def of_preview(case, edits=lambda: None):
        return lambda: (edits(), f.entry(case, "0.6", kind="fix", ref="-", line="soundness fix"))
    holds = "holds a package of the stable edition 0.4"
    check("the log names a justified difference of a preview edition that holds a package of a stable one", "PASS",
          differs("m"), of_preview("types/m"), "types/m: for review: it " + holds)
    check("the log names such a changed case", "PASS", {}, of_preview("types/m", lambda: f.case(
        "types/m", edition="0.6", expect=["error U2001 at src/main.una:9:5"], body=f.BODY)),
          "types/m (edition 0.6, changed): for review: it " + holds, stages=1)
    check("the log does not name one of a preview edition alone", "PASS", differs("p"), of_preview("types/p"),
          unwanted="holds a package")

    # The modes.
    check("an edition that is stable at the base and a preview at the candidate stops the gate", "UNREADABLE", {},
          lambda: previews(["0.5", "0.6"]), "edition 0.5 is stable at v0.7.2 and a preview at the candidate")
    check("a marker without its `is_preview` stops the gate", "UNREADABLE", {}, lambda: previews(["0.5", "0.6"], ["0.6"]),
          "marks 0.6 as a preview, and docs/spec/13-diagnostics-and-abi.md marks 0.5, 0.6")
    check("an `is_preview` without its marker stops the gate", "UNREADABLE", {}, lambda: previews([], ["0.6"]), "marks none")
    check("a flip whose markers stay stops the gate", "UNREADABLE", {},
          lambda: previews(["0.3", "0.4", "0.5", "0.6"], ["0.6"]), "marks 0.3, 0.4, 0.5, 0.6", preview)
    check("an `is_preview` that cannot be read stops the gate", "UNREADABLE", {}, lambda: f.write(
        gate.MANIFEST, "impl Edition {}\n"), "cannot be read")
    check("a repository with no preview edition is read", "FAIL", one, lambda: previews([]), "0.5: stable, 0.6: flip")

    # The evidence.
    proof("a valid review of another card fails", "FAIL", fix(cards=(8,)), "does not cover the card una#7")
    proof("a card of which the entry's is only a prefix fails", "FAIL", fix(card=12, cited="#7, #12", cards=(123,)),
          "does not cover the card una#12")
    proof("a changelog line that cites a longer number is not of the card", "FAIL", fix(card=12, cited="#7, #123", cards=(12,)),
          "does not cite its card, #12")
    proof("a changelog line that cites the number in another repository is not of the card", "FAIL",
          fix(card=12, cited="#7, una-bench#12", cards=(12,)), "does not cite its card, #12")
    proof("a line that cites the card as `una#N` passes", "PASS", fix(card=12, cited="#7, una#12", cards=(12,)))

    def another(head):
        """A second fix, of the same card, whose merged head the review names instead."""
        f.write(review_file, reviewed(land({FRAGMENTS + "7-other.md": "- **other** (#7; kind: security fix)\neditions: 0.4\n"
                                                                     "kind: security fix\n"})))
    proof("the right card with another fix's merged head fails", "FAIL", fix(then=another), "is not the head of this fix")

    def renamed(head):
        """A later merge that renames the fragment, whose head the review names."""
        f.git("checkout", "-q", "-B", "move")
        f.git("mv", FRAGMENTS + "7-s.md", FRAGMENTS + "7-t.md")
        moved = commit("move")
        f.git("checkout", "-q", "s")
        f.git("merge", "-q", "--no-ff", "-m", "merge", "move")
        f.write(review_file, reviewed(moved))
    proof("a merge that only renames the fragment is not the fix", "FAIL", fix(then=renamed), "is not the head of this fix")
    two = {"s": one["s"], "o": one["s"]}

    def second(cards):
        """A fix of two cards, with an entry for each."""
        return fix(card=7, cited="#7, #8", under="0.3, 0.4", cards=cards, also=lambda: f.write(gate.CHANGES, entries() + entry(
            "types/o", "0.3", "security-fix", "-", 8, 8, review_file)))
    check("one review for two cards passes", "PASS", two, second((7, 8)))
    check("one review for one of two cards fails", "FAIL", two, second((7,)), "types/o (both, edition 0.3)")
    proof("a fragment that does not name the entry's edition fails", "FAIL", fix(under="0.3"), "for `0.4` cites #7")
    proof("a fragment whose `kind:` field says another kind fails", "FAIL", fix(fields="stricter"),
          "is not the head of this fix")
    proof("a line that says another kind fails", "FAIL", fix(says="soundness fix"), "says `kind:` security fix")
    proof("a line that cites another issue fails", "FAIL", fix(issue=8, cited="#7"), "cites #8")
    proof("a head merged with one parent (a squash) fails", "FAIL", fix(how="squash"), "is not a merged head")
    proof("a head merged with one parent (a fast-forward) fails", "FAIL", fix(how="ff"), "is not a merged head")
    proof("a commit that is no merged head fails", "FAIL",
          fix(then=lambda _: f.write(review_file, reviewed(f.git("rev-parse", "HEAD").strip()))), "is not a merged head")
    proof("a review of a commit of the base fails", "FAIL", fix(then=lambda _: f.write(review_file, reviewed(old_head))),
          "is in v0.7.2 already")
    proof("two verdict lines fail", "FAIL", fix(more="verdict: pass\n"), "exactly one verdict line")
    proof("a second verdict in another form fails", "FAIL", fix(more="- **Verdict:** fail\n"), "exactly one verdict line")
    proof("no verdict line fails", "FAIL", fix(verdict=""), "exactly one verdict line")
    proof("a verdict with more words fails", "FAIL", fix(verdict="verdict: pass, with one High open"), "exactly one verdict line")
    proof("two commit lines fail", "FAIL", fix(more=f"commit: {'2' * 40}\n"), "exactly one line `commit:")
    proof("a second commit line in another form fails", "FAIL", fix(more="- **Commit:** another\n"), "exactly one line `commit:")
    proof("a short commit fails", "FAIL", fix(then=lambda h: f.write(review_file, reviewed(h[:12]))), "exactly one line `commit:")
    proof("a card line in another form fails", "FAIL", fix(more="card: #7\n"), "is not `card: una#N`")
    proof("a review file outside docs/reviews/ fails", "FAIL", fix(review="docs/7.md", then=lambda h: f.write(
        "docs/7.md", reviewed(h))), "has no review file docs/7.md")
    proof("a review file that is not there fails", "FAIL", fix(review=REVIEWS + "8.md"), "has no review file docs/reviews/8.md")
    heading = "Stable editions `0.3`, `0.4` and `0.5`: changes that may need edits"
    proof("an assembled changelog line under the stable heading passes", "PASS", fix(then=assembled(heading)))
    proof("one under the heading of a preview edition fails", "FAIL",
          fix(then=assembled("Edition `0.4` preview: changes that may need edits")), "no changelog line")
    proof("one under a stable heading that does not name the edition fails", "FAIL",
          fix(then=assembled("Stable editions `0.3` and `0.5`: changes that may need edits")), "no changelog line")
    proof("a line that was never a fragment fails", "FAIL",
          fix(then=assembled(heading, "- **y** (#7, `-`; kind: security fix)")), "is not the head of this fix")

    proof("a review file that is a symbolic link fails", "FAIL", fix(then=lambda _: (
        f.write("docs/7.md", reviewed(_)), f.remove_file(review_file), os.symlink("../7.md", f"{f.repo}/{review_file}"))),
          "has no review file docs/reviews/7.md")

    proof("an assembled line whose fragment does not name the entry's edition fails", "FAIL",
          fix(under="0.3", then=assembled(heading)), "is not the head of this fix")

    # What the review did not see.
    def reused(_head):
        """A later change of another case, with an entry that names the same review."""
        f.case("types/o", edition="0.3", expect=["ok"], body=f.BODY)
        f.write(gate.CHANGES, entries() + entry("types/o", "0.3", "security-fix", "-", 7, 7, review_file))
    proof("an entry that a later commit adds for the same review fails", "FAIL", fix(under="0.3, 0.4", then=reused),
          "types/o (edition 0.3, changed): security-fix '-' (#7): the reviewed commit")

    def early():
        """The entry lands before the fix, in a commit that the review does not name."""
        text = entries() + entry("types/s", "0.4", "security-fix", "-", 7, 7, review_file)
        f.write(gate.CHANGES, text)
        commit("the entry")
        fix(also=lambda: f.write(gate.CHANGES, text))()
    proof("an entry that landed before the fix fails", "FAIL", early, "does not add this entry")
    main = f"{gate.CONFORMANCE}/types/s/src/main.una"
    unseen = f"{main} is not at the candidate what it is at the reviewed commit"
    proof("a case whose expectations change again after the review fails", "FAIL", fix(then=lambda _: now(6)), unseen)
    proof("a case whose source changes again after the review fails", "FAIL",
          fix(then=lambda _: now(body=f.BODY + "\npub h() -> Int\n=\n  3\n")), unseen)
    proof("a case that is deleted after the review fails", "FAIL",
          fix(then=lambda _: f.remove(f"{gate.CONFORMANCE}/types/s")), "is not at the candidate")
    proof("a case that gains a file after the review fails", "FAIL",
          fix(then=lambda _: f.write(f"{gate.CONFORMANCE}/types/s/src/n.una", "module n\n")), "src/n.una is not at the candidate")
    proof("a case whose ordinary comments change after the review passes", "PASS",
          fix(then=lambda _: now(body=f.BODY + "-- a note\n")))

    def package(text="module m\n"):
        f.write("examples/fifth/ita.una", "ita x\n  version 0.1.0\n  edition 0.5\n\nrun\n  entry m\n  grants\n    console\n")
        f.write("examples/fifth/src/main.una", "-- key: fifth\n" + text)
    check("a package that stays as the review saw it passes", "PASS", differs("fifth"),
          fix(case="examples/fifth", edition="0.5", also=package))
    check("a package that changes after the review fails", "FAIL", differs("fifth"),
          fix(case="examples/fifth", edition="0.5", also=package, then=lambda _: package("module m\n\nuse std.list\n")),
          "examples/fifth/src/main.una is not at the candidate")
    check("`solver` whose pins change again after the review fails", "FAIL", locks(),
          solve(then=lambda _: changed("step_budget = 5", "step_budget = 7")), "verification.lock is not at the candidate")
    proof("a merge that holds a change of neither parent fails", "FAIL", fix(how="edited"), "is not what git makes of its two parents")
    for line in ("Final verdict: fail", "Verdict (round 2): fail", "The VERDICT is fail."):
        proof(f"a review with the line {line!r} too fails", "FAIL", fix(more=line + "\n"), "exactly one verdict line")

    def beside(says, digits=40):
        """Another review file that names the same commit, by this many digits."""
        return lambda head: f.write(REVIEWS + "security/7-round-2.md", f"# Another\n\n{says}\ncommit: {head[:digits]}\n")
    disputed = "docs/reviews/security/7-round-2.md names the commit"
    proof("another review file that fails the same commit fails", "FAIL", fix(then=beside("verdict: fail")), disputed)
    proof("one that names it by a short hash fails", "FAIL", fix(then=beside("Final verdict: fail", 9)), disputed)
    proof("another that passes the same commit passes", "PASS", fix(then=beside("verdict: pass")))
    proof("another that fails another commit passes", "PASS",
          fix(then=lambda _: beside("verdict: fail")("3" * 40)))

    proof("another whose name alone has the hash fails", "FAIL", fix(then=lambda head: f.write(
        f"{REVIEWS}7-{head[:12]}.md", "verdict: fail\n")), "names the commit")
    proof("another that has the hash after an underscore fails", "FAIL", fix(then=lambda head: f.write(
        f"{REVIEWS}8.md", f"verdict: fail\ntip_{head}\n")), "docs/reviews/8.md names the commit")

    # What the merge check reads.
    proof("a conflict solved by hand fails, whatever `.gitattributes` says later", "FAIL",
          lambda: (f.write("crates/y.rs", "base\n"), commit("y"),
                   fix(how="by hand", also=lambda: f.write("crates/y.rs", "branch\n"))()), "is not what git makes of its two parents")

    def replaced(_head):
        """A replace ref that shows the merge as a clean one."""
        commit("the review")
        bad = f.git("rev-parse", "HEAD^").strip()
        clean = f.git("merge-tree", "--write-tree", bad + "^1", bad + "^2").strip()
        good = f.git("commit-tree", clean, "-p", bad + "^1", "-p", bad + "^2", "-m", "merge").strip()
        f.git("replace", bad, good)
    proof("a replace ref does not hide a merge that holds another change", "FAIL", fix(how="edited", then=replaced),
          "is not what git makes of its two parents")
    for ref in f.git("replace", "-l").split():
        f.git("replace", "-d", ref)
    shim, path = os.path.join(f.tmp, "older"), os.environ["PATH"]
    os.mkdir(shim)
    with open(f"{shim}/git", "w", encoding="utf-8") as file:
        file.write('#!/bin/sh\nfor x; do case $x in --attr-source=*) echo "unknown option: $x" >&2; exit 129 ;; esac; done\n'
                   f'exec {shutil.which("git")} "$@"\n')
    os.chmod(f"{shim}/git", 0o755)
    os.environ["PATH"] = shim + os.pathsep + path
    proof("a git with no `--attr-source` stops the gate", "UNREADABLE", fix(), "unknown option: --attr-source")
    os.environ["PATH"] = path

    def renames(then=lambda _: None):
        """A fix that moves the case and changes it."""
        def move(column=5):
            f.remove(f"{gate.CONFORMANCE}/types/s")
            f.case("types/s2", edition="0.4", expect=[f"error U2001 at src/main.una:9:{column}"], body=f.BODY)
        return fix(also=move, then=lambda head: then(move))
    check("a case that the fix renames and changes passes", "PASS", {}, renames(), stages=1)
    check("one that changes at its new path after the review fails", "FAIL", {}, renames(lambda move: move(6)),
          "types/s2/src/main.una is not at the candidate", stages=1)

    # Units of the lock.
    def unit(name, ok):
        f.results.append(("stable: " + name, bool(ok), []))
    registry = "\npackage util\n  version 0.1.0\n"
    unit("the pins of an `ita.lock` alone are the lock", pins_alone("deps/x/ita.lock", package_lock.encode(), package_lock.replace(
        "5.1.0", "5.2.0").encode()))
    unit("the version of a package in an `ita.lock` is not a pin", not pins_alone("ita.lock", (package_lock + registry).encode(), (
        package_lock + registry.replace("0.1.0", "0.2.0")).encode()))
    unit("the pins of a `verification.lock` alone are the lock, and its seed is not", pins_alone(
        LOCK, solver_lock.encode(), solver_lock.replace("5.1.0", "5.2.0").encode()) and not pins_alone(
        LOCK, solver_lock.encode(), solver_lock.replace("seed = 0", "seed = 1").encode()))
    unit("the clock of the gate is the machine's", machine is time.time)
    unit("another file is no lock", not pins_alone("src/main.una", b"  version 1\n", b"  version 2\n"))
    slice_judge = Judge.__new__(Judge)
    slice_judge.gate, slice_judge.base, slice_judge.cand = gate, None, None
    slice_judge.old, slice_judge.new, slice_judge.named_stable = set(), set(), set()
    versions = [(differential.Program("hunt-slice", "hunt/s", "0.4", revision, (("ita.lock", revision),), (), (), ()),
                 {"base": f"previous on {revision}", "candidate": f"candidate on {revision}"}) for revision in ("base", "candidate")]
    unit("a program of the hunt's slice whose lock is rewritten is compared across its versions", slice_judge.pair(versions, {
        "base": package_lock.encode(), "candidate": package_lock.replace("steps 5", "steps 6").encode()})
        == ("previous on base", "candidate on candidate"))

    # The bound of a conformance fix, and trust.
    check("a conformance fix whose rule the tag lacks fails", "FAIL", one, fix("conformance-fix", ref="spec/29 §5 rule 99"), "no rule 99")
    accepts = {"s": {"check": {"old": f.errors("U2001 9:3")}}}
    check("a conformance fix that accepts a refused program fails when its line is silent", "FAIL", accepts,
          fix("conformance-fix", ref=rule), "also says `kind:` looser")
    check("the same passes when its line says looser", "PASS", accepts,
          fix("conformance-fix", ref=rule, says="conformance fix, looser", fields="conformance fix, looser"))
    granted = f"{gate.CONFORMANCE}/types/s/ita.una"
    check("a conformance fix that gains a grant fails", "FAIL", {}, fix("conformance-fix", ref=rule, files={
        granted: "ita s\n  version 0.1.0\n  edition 0.4\n\nrun\n  entry m\n  grants\n    clock\n"}), "gains the grant")
    check("a conformance fix of a deleted case fails", "FAIL", {}, fix("conformance-fix", ref=rule, also=lambda: f.remove(
        f"{gate.CONFORMANCE}/types/s")), "cannot be held to its bound")
    proof("a changed case with a security fix passes at stage 1", "PASS", fix())
    trust = {"trusted_modules": [], "server": None}
    for name, old, new, grows in (
            ("a trusted module more", {"tcb": trust}, {"tcb": dict(trust, trusted_modules=["m"])}, "tcb"),
            ("a part that was null", {"tcb": trust}, {"tcb": dict(trust, server="una-http/serve")}, "tcb"),
            ("a new key of `tcb`", {"tcb": trust}, {"tcb": dict(trust, other=1)}, "tcb"),
            ("an entry of `out_of_model` more", {"out_of_model": ["a"]}, {"out_of_model": ["a", "b"]}, "out_of_model"),
            ("an entry of `out_of_model` less", {"out_of_model": ["a", "b"]}, {"out_of_model": ["b"]}, None),
            ("a part that becomes null", {"tcb": dict(trust, server="x")}, {"tcb": trust}, None),
            ("a trusted module less", {"tcb": dict(trust, trusted_modules=["m"])}, {"tcb": trust}, None)):
        documents = {"s": {"report": {"old": report(**old), "new": report(**new)}}}
        check(f"a conformance fix with {name} {'fails' if grows else 'passes'}", "FAIL" if grows else "PASS", documents,
              fix("conformance-fix", ref=rule), f"the report's {grows} grow, which only" if grows else "justified")
        if grows:
            check(f"a security fix with {name} passes, and the log says so", "PASS", documents, fix(),
                  f"the report's {grows} grow: review")
    check("growth behind another difference is seen", "FAIL", {"s": {
        "check": {"new": warned("1:1")}, "report": {"old": report(tcb=trust), "new": report(tcb=dict(trust, server="x"))}}},
        fix("conformance-fix", ref=rule), "the report's tcb grow")

    # Edition 0.3 as a stable edition: the bound, and not the terms of its preview.
    accepted, conformance = {"o": accepts["s"]}, dict(kind="conformance-fix", case="types/o", edition="0.3", ref=rule)
    check("a conformance fix of edition 0.3 that accepts a refused program fails when its line is silent", "FAIL", accepted,
          fix(**conformance), "also says `kind:` looser")
    check("the same in edition 0.3 passes when its line says looser", "PASS", accepted,
          fix(**conformance, says="conformance fix, looser", fields="conformance fix, looser"))
    check("one of edition 0.3 with no rule fails", "FAIL", accepted, fix(**dict(conformance, ref="-"),
          says="conformance fix, looser", fields="conformance fix, looser"), "types/o (both, edition 0.3)")
    check("one of edition 0.3 that drops a boundary fails", "FAIL", {}, fix(**dict(conformance, case="types/t"), also=lambda: f.write(
        f"{gate.CONFORMANCE}/types/t/una.toml", f.TOML.replace('vendor = ["Console[print]"]\n', ""))),
        "gains the grant no more boundaries vendor")

    # What only a preview has: `looser`, and an internal error of the previous release alone.
    check("a `looser` entry fails where the candidate accepts a refused program", "FAIL", accepts,
          fix("looser", ref=rule, card=None, review=None), "a stable edition has no `looser`")
    check("a `looser` entry of edition 0.3 with `permits` fails", "FAIL", accepted, fix("looser", "types/o", "0.3", rule, card=None,
          review=None, given={"permits": "A later release MAY also accept it."}), "a stable edition has no `looser`")
    check("a `looser` entry with a card and a review stops the gate", "UNREADABLE", accepts, fix("looser", ref=rule), "is not {case")
    stop = f.errors("U8001 6:1", exit=3)
    stops = {"n": {command: {"old": stop} for command in ("check", "obligations", "report")}}
    stops["n"]["core"] = {"old": {"exit": 3, "doc": {"schema": "una.core/1", "complete": False}}}
    named = {previous_error.FIELD: "U8001 src/main.una 6:1 m", "obligations": "none"}

    def new_case(edition="0.4"):
        return lambda: f.case("types/n", edition=edition)
    only = "only a preview has this exception"
    crash = dict(conformance, case="types/n", edition="0.4", says="conformance fix, looser", fields="conformance fix, looser", given=named)
    check("an internal error of the previous release alone is INCOMPLETE", "INCOMPLETE", stops, new_case(), "previous: ")
    check("a conformance fix that names it fails", "FAIL", stops, fix(**crash, also=new_case()), only)
    check("one that names it at stage 1 fails", "FAIL", {}, fix(**dict(crash, case="types/s"), also=now), only, stages=1)
    for kind in ("security-fix", "soundness-fix"):
        check(f"a `{kind}` that names it stops the gate", "UNREADABLE", stops, fix(kind, "types/n", given=named, also=new_case()),
              "is not {case")
    check("a conformance fix that names it at the flip fails", "FAIL", stops, flip(fix(**crash, also=new_case())), only, preview)

    def crashed(_head=None):
        """The same case in the preview edition, with an entry of its own."""
        new_case("0.6")()
        f.entry("types/n", "0.6", "soundness fix", kind="fix", ref="-", **named)
    check("an entry of a preview edition that names it passes beside stable editions", "PASS", stops, crashed,
          "justified: tests/conformance/types/n (candidate, edition 0.6)")
    check("`solver` beside it fails, since the previous release gives no status there", "FAIL", dict(locks(), **stops),
          solve(then=crashed), "no obligation there whose status could stay")
    wrong = {"n": dict(stops["n"], check={"old": stop, "new": f.errors("U2001 6:1")})}
    check("`solver` beside one that is INCOMPLETE does not pass", "INCOMPLETE", dict(locks(), **wrong), solve(then=crashed),
          "are not the ones that the case expects", unwanted="names no change")

    # Both modes in one window.
    mixed = dict(one, **differs("p"))

    def both(kind):
        """A valid entry of the preview edition, with this one for the stable edition."""
        def edits():
            fix(kind, **({} if kind in KINDS else {"card": None, "review": None}))()
            f.write(gate.CHANGES, entries() + entry("types/p", "0.6", "fix", "-", 9, None, None))
            f.write(FRAGMENTS + "9-p.md", "- **p** (#9, a change of the edition `0.6` preview; kind: soundness fix)\n"
                                          "editions: 0.6\nkind: soundness fix\n")
        return edits
    check("entries of both modes in one window pass, each in its mode", "PASS", mixed, both("security-fix"))
    check("a preview kind for a stable edition beside a valid entry of a preview fails", "FAIL", mixed, both("fix"),
          "a stable edition has no `fix`")
    check("a stable kind for a preview edition fails", "FAIL", differs("p"), fix(case="types/p", edition="0.6"),
          "`security-fix` is a kind of stable editions")
    check("a conformance fix of a preview edition with `card` and `review` fails", "FAIL", differs("p"),
          fix("conformance-fix", "types/p", "0.6", rule), "are fields of stable editions")
    clock = machine
