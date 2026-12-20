#!/usr/bin/env python3
"""Checks the classification table of every Accepted record (ADR 0144 G1, #3356).

ADR 0144 G1 asks for a committed table, docs/plan/editions-0.3-0.5-adr-classification.md, that
classifies every Accepted record under docs/adr, read with its latest amendment, by what it does
to editions 0.3, 0.4 and 0.5, and for a script, run by release gate `docs`, that fails if a
record is missing from the table or if the table is older than a record's latest amendment.
This is that script. It reads no git history and no clock: "older" is two checks on the files
themselves, a comparison of the dates written in them and a comparison of each record's bytes
with the hash its row recorded when it was read.

A record is a file docs/adr/NNNN-*.md. Its status is its first `- Status:` line (outside fenced
code blocks). After optional bold marks, the status MUST start with one of the words
`Accepted`, `Proposed`, `Provisional`, `Superseded`, `Rejected` or `Withdrawn`; a record with
no such line, or whose line starts with another word, fails the check, so a change of format
never drops a record from the table silently. The record is Accepted when that word is
`Accepted` ("Accepted, on a condition", "Accepted by the Owner on ..." and
"Accepted (2026-11-06)" are Accepted; "Proposed | Accepted | ..." of the template,
"Superseded by 0025" and "Proposed" are not).

A record's latest date is the newest ISO date (YYYY-MM-DD) among:
- the dates of its first `- Status:` and `- Date:` lines, as when it was accepted or revised,
  but not a deadline, a date right after "by", "before" or "until";
- every date of every heading (`#` to `######`) whose text holds the word "amendment" or "note"
  (any case, singular or plural), such as `## Amendment (2026-12-10, Accepted): ...`,
  `## Note (2026-10-16): ...`, `### Amendment on 2026-10-23 (ADR 0125)` or
  `## Appendix A. Amendments to accepted records, appended on 2026-11-06`, so a heading that
  names when an amendment was written and when it was accepted counts the later one;
- the date of a paragraph that starts `Note (YYYY-MM-DD`, `Amendment (YYYY-MM-DD` or
  `Implementation note (YYYY-MM-DD`, bold or not: the dated notes written without a heading.
Lines inside fenced code blocks are not read.

A row of the table is a Markdown table row whose first cell is a record number, four digits.
Its cells are: the record, its title, its class, the date the row was read through
(YYYY-MM-DD), the first 12 hex digits (lowercase) of the SHA-256 of the record file's bytes
when the row was read, its evidence or amendment, and a note. The class is one of:
- `Binds 0.3-0.5, landed`
- `Binds 0.3-0.5, moved`
- `Binds every edition`
- `Tooling or other editions only`
- `Binds 0.3-0.5, open` (a record that binds these editions and has neither landed nor been
  moved: a G1 gap, counted and printed; it fails this script only in final mode, below)

The check fails when:
- a record has no Status line, or one that starts with none of the words above;
- an Accepted record has no row, or more than one;
- a row names a record that does not exist, or one that is not Accepted;
- a row's class is not one of the five, or its date is not a date;
- a row of a `landed`, `moved` or `open` class has an empty evidence cell;
- a record's latest date is later than the date its row was read through;
- a row's hash is not 12 lowercase hex digits, or differs from the first 12 hex digits of the
  SHA-256 of the record file as it is now: the record changed since its row was read, by an
  amendment with an older date, an acceptance written only in an amendment's own Status line,
  or any other edit, and the row must be read again;
- in final mode, any row is `open`. ADR 0144 G1 names four classes, and "a gate that cannot be
  confirmed counts as failed" (ADR 0144, rule 4); `open` only counts the gaps while editions
  0.3 to 0.5 are previews. Final mode is on with `--final`, and on by itself as soon as
  `Edition::is_preview` (crates/una-project/src/manifest.rs) no longer returns true for all
  three of `V0_3`, `V0_4` and `V0_5`, that is, in the stabilizing release and after it. If that
  function cannot be read, final mode is on (fail closed).

It prints one summary line on stdout, and on failure one line per problem, then the summary,
on stderr. Exit code 0 on PASS, 1 on FAIL, 2 on a usage error.

Usage:
  scripts/adr-classification.py              check the table of this checkout
  scripts/adr-classification.py --final      also fail on any open row
  scripts/adr-classification.py --self-test  check that each kind of problem is refused
"""

import hashlib
import os
import re
import sys
import tempfile

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
ADR_DIR = "docs/adr"
TABLE = "docs/plan/editions-0.3-0.5-adr-classification.md"

LANDED = "Binds 0.3-0.5, landed"
MOVED = "Binds 0.3-0.5, moved"
EVERY = "Binds every edition"
TOOLING = "Tooling or other editions only"
OPEN = "Binds 0.3-0.5, open"
CLASSES = [LANDED, MOVED, EVERY, TOOLING, OPEN]
NEEDS_EVIDENCE = {LANDED, MOVED, OPEN}

RECORD = re.compile(r"^(\d{4})-.*\.md$")
STATUS = re.compile(r"^- Status:\s*(.*)$")
STATUS_WORDS = ["Accepted", "Proposed", "Provisional", "Superseded", "Rejected", "Withdrawn"]
STATUS_VALUE = re.compile(r"^\**\s*(" + "|".join(STATUS_WORDS) + r")\b")
DIGEST = re.compile(r"[0-9a-f]{12}")
DATE_LINE = re.compile(r"^- Date:\s*(.*)$")
HEADING = re.compile(r"^ {0,3}#{1,6}\s+(.*)$")
AMENDING = re.compile(r"\b(amendments?|notes?)\b", re.IGNORECASE)
ISO_DATE = re.compile(r"\b(\d{4})-(\d{2})-(\d{2})\b")
DEADLINE = re.compile(r"\b(by|before|until)\s*\**\s*$", re.IGNORECASE)
PARAGRAPH = re.compile(r"^\**(?:Amendment|Note|Implementation note)\s*\((\d{4}-\d{2}-\d{2})")
ROW = re.compile(r"^\s*\|\s*(\d{4})\s*\|")
FENCE = re.compile(r"^ {0,3}(`{3,}|~{3,})")
MANIFEST = "crates/una-project/src/manifest.rs"
IS_PREVIEW = re.compile(r"fn is_preview\(self\) -> bool \{(.*?)\n    \}", re.DOTALL)
TRUE_ARM = re.compile(r"((?:Edition::V\d+_\d+\s*\|?\s*)+)=>\s*true")


def editions_are_previews(root):
    """True when `Edition::is_preview` returns true for V0_3, V0_4 and V0_5; False when it does
    not, or when it cannot be read (final mode then applies: fail closed)."""
    try:
        with open(os.path.join(root, MANIFEST), encoding="utf-8") as f:
            body = IS_PREVIEW.search(f.read())
    except OSError:
        return False
    if not body:
        return False
    arms = TRUE_ARM.findall(body.group(1))
    if len(arms) != 1:
        return False
    previews = set(re.findall(r"V\d+_\d+", arms[0]))
    return {"V0_3", "V0_4", "V0_5"} <= previews


def dates(text):
    """The valid ISO dates in `text`, as strings."""
    found = []
    for m in ISO_DATE.finditer(text):
        month, day = int(m.group(2)), int(m.group(3))
        if 1 <= month <= 12 and 1 <= day <= 31:
            found.append(m.group(0))
    return found


def history(text):
    """The dates of a Status or Date line that are not deadlines."""
    return [
        m.group(0)
        for m in ISO_DATE.finditer(text)
        if dates(m.group(0)) and not DEADLINE.search(text[: m.start()])
    ]


def read_record(path):
    """(status word or None, status text or None, latest date or None, SHA-256 hex) of the
    record at `path`. The status word is one of STATUS_WORDS; it is None when the record has no
    `- Status:` line (status text None) or one that starts with no such word."""
    status = None
    date_line = None
    latest = []
    fence = None
    with open(path, "rb") as f:
        raw = f.read()
    digest = hashlib.sha256(raw).hexdigest()
    for line in raw.decode("utf-8").split("\n"):
        m = FENCE.match(line)
        if m:
            if fence is None:
                fence = m.group(1)[0]
            elif m.group(1)[0] == fence:
                fence = None
            continue
        if fence is not None:
            continue
        if status is None:
            m = STATUS.match(line)
            if m:
                status = m.group(1)
                latest.extend(history(status))
                continue
        if date_line is None:
            m = DATE_LINE.match(line)
            if m:
                date_line = m.group(1)
                latest.extend(history(date_line))
                continue
        m = HEADING.match(line)
        if m and AMENDING.search(m.group(1)):
            latest.extend(dates(m.group(1)))
            continue
        m = PARAGRAPH.match(line)
        if m:
            latest.extend(dates(m.group(1)))
    word = STATUS_VALUE.match(status) if status is not None else None
    return (word.group(1) if word else None), status, (max(latest) if latest else None), digest


class Record:
    """A record under docs/adr, as this script reads it."""

    def __init__(self, name, word, status, latest, digest):
        self.name = name
        self.word = word
        self.status = status
        self.latest = latest
        self.digest = digest

    @property
    def accepted(self):
        return self.word == "Accepted"


def records(root):
    """Every record under docs/adr: {number: Record}, by number."""
    out = {}
    directory = os.path.join(root, ADR_DIR)
    for name in sorted(os.listdir(directory)):
        m = RECORD.match(name)
        if m:
            out[m.group(1)] = Record(name, *read_record(os.path.join(directory, name)))
    return out


def cells(line):
    """The cells of a Markdown table row, without the outer pipes; `\\|` stays in its cell."""
    inner = line.strip()
    if inner.startswith("|"):
        inner = inner[1:]
    if inner.endswith("|") and not inner.endswith("\\|"):
        inner = inner[:-1]
    parts = re.split(r"(?<!\\)\|", inner)
    return [p.strip() for p in parts]


def rows(text):
    """The rows of the table: (line number, cells), in order."""
    out = []
    fence = None
    for number, line in enumerate(text.split("\n"), 1):
        m = FENCE.match(line)
        if m:
            if fence is None:
                fence = m.group(1)[0]
            elif m.group(1)[0] == fence:
                fence = None
            continue
        if fence is None and ROW.match(line):
            out.append((number, cells(line)))
    return out


def problems(root, final=False):
    """(problems, counts of each class, number of Accepted records, number of rows)."""
    final = final or not editions_are_previews(root)
    found = []
    known = records(root)
    for adr, record in known.items():
        where = f"{ADR_DIR}/{record.name}"
        if record.status is None:
            found.append(
                f"{where}: ADR {adr} has no `- Status:` line, so this script cannot tell whether"
                " it is Accepted"
            )
        elif record.word is None:
            found.append(
                f"{where}: ADR {adr}: its status, {record.status!r}, starts with none of"
                f" {', '.join(STATUS_WORDS)}, so this script cannot tell whether it is Accepted"
            )
    accepted = sorted(n for n, record in known.items() if record.accepted)
    path = os.path.join(root, TABLE)
    if not os.path.isfile(path):
        return [f"{TABLE}: no such file"], {}, len(accepted), 0
    with open(path, encoding="utf-8") as f:
        table = rows(f.read())
    counts = {c: 0 for c in CLASSES}
    seen = {}
    for number, row in table:
        where = f"{TABLE}:{number}"
        if len(row) != 7:
            found.append(f"{where}: a row has 7 cells, this one has {len(row)}")
            continue
        adr, _title, klass, read, digest, evidence, _note = row
        if adr in seen:
            found.append(f"{where}: ADR {adr} has a row already, at line {seen[adr]}")
            continue
        seen[adr] = number
        if adr not in known:
            found.append(f"{where}: ADR {adr} names no record under {ADR_DIR}")
            continue
        record = known[adr]
        if not record.accepted:
            found.append(f"{where}: ADR {adr} is not Accepted, so it has no row")
            continue
        latest = record.latest
        if klass not in CLASSES:
            found.append(f"{where}: ADR {adr}: the class {klass!r} is not one of {CLASSES}")
        else:
            counts[klass] += 1
            if klass == OPEN and final:
                found.append(
                    f"{where}: ADR {adr} is open in final mode: G1 holds only when every record"
                    " that binds editions 0.3 to 0.5 has landed or moved (ADR 0144, rule 4)"
                )
            if klass in NEEDS_EVIDENCE and not evidence:
                found.append(f"{where}: ADR {adr}: a row of class {klass!r} names its evidence")
        if not re.fullmatch(r"\d{4}-\d{2}-\d{2}", read) or dates(read) != [read]:
            found.append(f"{where}: ADR {adr}: the date read through, {read!r}, is not YYYY-MM-DD")
        elif latest is not None and latest > read:
            found.append(
                f"{where}: ADR {adr} has a date {latest}, later than the row, read through {read}:"
                " read the record again"
            )
        if not DIGEST.fullmatch(digest):
            found.append(
                f"{where}: ADR {adr}: the record hash, {digest!r}, is not the first 12 hex digits"
                " (lowercase) of a SHA-256"
            )
        elif digest != record.digest[:12]:
            found.append(
                f"{where}: ADR {adr} changed since its row was read; read it again (the row says"
                f" {digest}, {ADR_DIR}/{record.name} now hashes to {record.digest[:12]})"
            )
    for adr in accepted:
        if adr not in seen:
            found.append(f"{TABLE}: ADR {adr} is Accepted and has no row")
    return found, counts, len(accepted), len(table)


def summary(counts, accepted, table):
    parts = [
        f"{counts.get(LANDED, 0)} landed",
        f"{counts.get(MOVED, 0)} moved",
        f"{counts.get(EVERY, 0)} every edition",
        f"{counts.get(TOOLING, 0)} tooling or other editions",
        f"{counts.get(OPEN, 0)} open",
    ]
    return f"{accepted} Accepted records, {table} rows: " + ", ".join(parts)


def check(root, final=False):
    found, counts, accepted, table = problems(root, final)
    if found:
        print("\n".join(found), file=sys.stderr)
        print(f"adr-classification: FAIL ({len(found)} problems; {summary(counts, accepted, table)})",
              file=sys.stderr)
        return 1
    print(f"adr-classification: PASS ({summary(counts, accepted, table)})")
    return 0


def self_test():
    """Each kind of problem is refused, and a good table passes."""
    record = "# ADR {n}: Title\n\n- Status: {status}\n- Date: {date}\n\n## Decision\n\nText.\n{extra}"
    fixtures = {
        "0000-template.md": (
            "Proposed | Accepted | Provisional (implemented, pending human review)"
            " | Superseded by NNNN",
            "2026-09-28",
            "",
        ),
        "0001-plain.md": ("Accepted", "2026-09-28", ""),
        "0002-amended.md": (
            "Accepted",
            "2026-09-29",
            "\n## Amendment (2026-10-25): a change\n\nText.\n"
            "\n## Amendment (2026-12-13, Accepted 2026-12-14): another\n\nText.\n"
            "\n```\n## Amendment (2027-01-01): in a code block, not a heading\n```\n",
        ),
        "0003-noted.md": (
            "**Accepted by the Owner on 2026-12-01**",
            "2026-11-30",
            "\n### Note (2026-12-02): a dated note\n\nText.\n"
            "\n## Questions (2027-01-01): answered later\n",
        ),
        "0004-proposed.md": ("Proposed", "2026-11-06", ""),
        "0007-deadline.md": (
            "Accepted (2026-11-06)",
            "2026-10-27 (revised 2026-11-05). Its notes land **by 2027-01-08**, before 2027-02-19",
            "\nNote (2026-11-10): a dated note without a heading.\n"
            "\n- **Note 1,** by 2027-03-01: a plan item, not a note.\n",
        ),
        "0005-superseded.md": ("Superseded by 0001", "2026-09-29", ""),
        "0006-conditional.md": ("Accepted, on a condition: none", "2026-10-15", ""),
    }
    head = (
        "# Table\n\n| ADR | Title | Class | Read through | Record SHA-256 (first 12) |"
        " Evidence or amendment | Note |\n|---|---|---|---|---|---|---|\n"
    )
    # HASH in a row stands for the first 12 hex digits of its record's current SHA-256.
    good_rows = {
        "0001": f"| 0001 | Plain | {TOOLING} | 2026-09-28 | HASH |  | a b \\| c |",
        "0002": f"| 0002 | Amended | {LANDED} | 2026-12-14 | HASH | docs/spec/x.md:1 | |",
        "0003": f"| 0003 | Noted | {EVERY} | 2026-12-02 | HASH | | |",
        "0006": f"| 0006 | Conditional | {MOVED} | 2026-12-20 | HASH | ADR 0006 amendment of 2026-12-10 | |",
        "0007": f"| 0007 | Deadline | {EVERY} | 2026-11-10 | HASH | | |",
    }
    bad = {
        "an Accepted record with no row": {"0006": None},
        "a row of a Proposed record": {"0004": f"| 0004 | P | {TOOLING} | 2026-12-20 | HASH | | |"},
        "a row of a Superseded record": {
            "0005": f"| 0005 | S | {TOOLING} | 2026-12-20 | HASH | | |"
        },
        "a row of the template": {"0000": f"| 0000 | T | {TOOLING} | 2026-12-20 | HASH | | |"},
        "a row of a record that does not exist": {
            "0009": f"| 0009 | Ghost | {TOOLING} | 2026-12-20 | 000000000000 | | |"
        },
        "a row read before an amendment's acceptance date": {
            "0002": f"| 0002 | Amended | {LANDED} | 2026-12-13 | HASH | docs/spec/x.md:1 | |"
        },
        "a row read before a dated note": {
            "0003": f"| 0003 | Noted | {EVERY} | 2026-12-01 | HASH | | |"
        },
        "a row read before a dated note without a heading": {
            "0007": f"| 0007 | Deadline | {EVERY} | 2026-11-09 | HASH | | |"
        },
        "a row read before the record's Date line": {
            "0001": f"| 0001 | Plain | {TOOLING} | 2026-09-27 | HASH |  | |"
        },
        "a second row of a record": {
            "0001b": f"| 0001 | Plain again | {TOOLING} | 2026-09-28 | HASH | | |"
        },
        "a class that is not one of the five": {
            "0001": "| 0001 | Plain | binds | 2026-09-28 | HASH | | |"
        },
        "a date that is not a date": {
            "0001": f"| 0001 | Plain | {TOOLING} | 2026-13-40 | HASH | | |"
        },
        "a date in another form": {
            "0001": f"| 0001 | Plain | {TOOLING} | 28 Sep 2026 | HASH | | |"
        },
        "a landed row without evidence": {
            "0002": f"| 0002 | Amended | {LANDED} | 2026-12-14 | HASH |  | |"
        },
        "a moved row without evidence": {
            "0006": f"| 0006 | Conditional | {MOVED} | 2026-12-20 | HASH | | |"
        },
        "a row with a missing cell": {
            "0001": f"| 0001 | Plain | {TOOLING} | 2026-09-28 | HASH |  |"
        },
        "a row without its hash": {
            "0001": f"| 0001 | Plain | {TOOLING} | 2026-09-28 | | | |"
        },
        "a hash that is not 12 lowercase hex digits": {
            "0001": f"| 0001 | Plain | {TOOLING} | 2026-09-28 | ABCDEF012345 | | |"
        },
        "a hash of another record": {
            "0001": f"| 0001 | Plain | {TOOLING} | 2026-09-28 | HASH0002 | | |"
        },
    }
    # Records whose Status cannot be read: each is refused with a good table.
    bad_records = {
        "a record with no Status line": (
            "0008-no-status.md",
            "# ADR 0008: Title\n\n- Date: 2026-09-28\n\n## Decision\n\nText.\n",
        ),
        "a record whose Status line starts with another word": (
            "0008-unreadable.md",
            "# ADR 0008: Title\n\n- Status: Approved\n- Date: 2026-09-28\n",
        ),
        "a record whose Status line is empty": (
            "0008-empty.md",
            "# ADR 0008: Title\n\n- Status:\n- Date: 2026-09-28\n",
        ),
        "a record whose only Status line is in a code block": (
            "0008-fenced.md",
            "# ADR 0008: Title\n\n```\n- Status: Accepted\n```\n\n- Date: 2026-09-28\n",
        ),
    }
    failures = []
    checked = 0
    with tempfile.TemporaryDirectory() as tmp:
        os.makedirs(os.path.join(tmp, ADR_DIR))
        os.makedirs(os.path.join(tmp, os.path.dirname(TABLE)))
        os.makedirs(os.path.join(tmp, os.path.dirname(MANIFEST)))
        preview_fn = (
            "impl Edition {{\n    pub fn is_preview(self) -> bool {{\n        match self {{\n"
            "            {stable} => false,\n            {preview} => true,\n"
            "        }}\n    }}\n}}\n"
        )

        def manifest(stable, preview):
            with open(os.path.join(tmp, MANIFEST), "w", encoding="utf-8") as f:
                f.write(preview_fn.format(stable=stable, preview=preview))

        def write(name, text):
            with open(os.path.join(tmp, ADR_DIR, name), "w", encoding="utf-8") as f:
                f.write(text)

        manifest("Edition::V0_1 | Edition::V0_2", "Edition::V0_3 | Edition::V0_4 | Edition::V0_5")
        for name, (status, date, extra) in fixtures.items():
            write(name, record.format(n=name[:4], status=status, date=date, extra=extra))
        hashes = {n: r.digest[:12] for n, r in records(tmp).items()}

        def run(changes, final=False):
            table = dict(good_rows)
            for key, row in changes.items():
                if row is None:
                    table.pop(key, None)
                else:
                    table[key] = row
            lines = []
            for key in sorted(table):
                row = table[key].replace("HASH0002", hashes["0002"])
                lines.append(row.replace("HASH", hashes.get(key[:4], "000000000000")))
            body = head + "\n".join(lines) + "\n"
            body += "\n```\n| 0004 | In a code block | x | y | z | | |\n```\n"
            with open(os.path.join(tmp, TABLE), "w", encoding="utf-8") as f:
                f.write(body)
            return problems(tmp, final)

        found, counts, accepted, table = run({})
        if found:
            failures.append(f"a good table was refused: {found}")
        if accepted != 5 or table != 5:
            failures.append(f"a good table counts {accepted} Accepted records and {table} rows, not 5 and 5")
        known = records(tmp)
        expected = {
            "0001": "2026-09-28",
            "0002": "2026-12-14",
            "0003": "2026-12-02",
            "0007": "2026-11-10",
        }
        for adr, date in expected.items():
            if known[adr].latest != date:
                failures.append(f"ADR {adr}'s latest date is {known[adr].latest}, expected {date}")
        for adr, word in {"0000": "Proposed", "0004": "Proposed", "0005": "Superseded"}.items():
            if known[adr].word != word:
                failures.append(f"ADR {adr}'s status reads as {known[adr].word}, expected {word}")
        for name, changes in bad.items():
            checked += 1
            if not run(changes)[0]:
                failures.append(f"accepted {name}")

        # A record changed after its row was read, with no new date: an amendment dated before
        # the row's date, and an amendment's acceptance in its own Status line.
        path = os.path.join(tmp, ADR_DIR, "0002-amended.md")
        with open(path, encoding="utf-8") as f:
            original = f.read()
        for name, extra in [
            ("a record amended later with an older date",
             "\n## Amendment (2026-10-01): written later, dated earlier\n\nText.\n"),
            ("a record whose amendment is accepted in its own Status line",
             "\n## Amendment (2026-11-25): a third\n\n- Status: Accepted\n\nText.\n"),
            ("a record with a one-character edit", " "),
        ]:
            with open(path, "w", encoding="utf-8") as f:
                f.write(original + extra)
            checked += 1
            if not any("changed since its row was read" in p for p in run({})[0]):
                failures.append(f"accepted {name}")
        with open(path, "w", encoding="utf-8") as f:
            f.write(original)

        for name, (file, text) in bad_records.items():
            write(file, text)
            checked += 1
            if not any("cannot tell whether it is Accepted" in p for p in run({})[0]):
                failures.append(f"accepted {name}")
            os.remove(os.path.join(tmp, ADR_DIR, file))

        open_row = {"0003": f"| 0003 | Noted | {OPEN} | 2026-12-02 | HASH | ADR 0003 amendment | |"}
        if run(open_row)[0]:
            failures.append("refused an open row while editions 0.3 to 0.5 are previews")
        for name, final, stable, preview in [
            ("an open row with --final", True, "Edition::V0_1 | Edition::V0_2",
             "Edition::V0_3 | Edition::V0_4 | Edition::V0_5"),
            ("an open row once edition 0.4 is stable", False,
             "Edition::V0_1 | Edition::V0_2 | Edition::V0_4", "Edition::V0_3 | Edition::V0_5"),
            ("an open row once 0.3 to 0.5 are stable", False,
             "Edition::V0_1 | Edition::V0_2 | Edition::V0_3 | Edition::V0_4 | Edition::V0_5",
             "Edition::V0_6"),
        ]:
            manifest(stable, preview)
            checked += 1
            if not run(open_row, final)[0]:
                failures.append(f"accepted {name}")
        os.remove(os.path.join(tmp, MANIFEST))
        checked += 1
        if not run(open_row)[0]:
            failures.append("accepted an open row when is_preview cannot be read")
        if run({})[0]:
            failures.append("refused a good table without open rows when is_preview cannot be read")
        os.remove(os.path.join(tmp, TABLE))
        checked += 1
        if not problems(tmp)[0]:
            failures.append("accepted a checkout without the table")
    if failures:
        print("\n".join(failures), file=sys.stderr)
        print(f"adr-classification: self-test FAIL ({len(failures)})", file=sys.stderr)
        return 1
    print(f"adr-classification: self-test PASS ({checked} bad cases refused, 2 good tables passed)")
    return 0


def main(args):
    if args == ["--self-test"]:
        return self_test()
    if args == ["--final"]:
        return check(ROOT, final=True)
    if args:
        print(__doc__, file=sys.stderr)
        return 2
    return check(ROOT)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
