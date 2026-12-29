"""The saturation counters of the hunt (#2907): the saturation rule of ADR 0144, gate G8 of the
stabilizing record of editions 0.3 to 0.5.

One TSV file, always named with `--tsv`, holds one row per exploratory round (`hunt explore`) and
per adversarial sweep. Its counter columns are recomputed from the rows on every write, so the file
keeps the counters and no edit of one row can leave them stale. It is a working file: a row can say
that a finding waits for triage, so it is written only outside every Git repository.

The record that ADR 0144 G8 commits under `docs/validation/hunt/` is `export`'s: one JSON file per
round or sweep, with its seed, commit, programs per edition and family, the severity and triage
reference of each finding, and the SHA-256 of its log. `export` refuses a row not yet triaged, and
writes outside every repository too: a person reads the file and commits it, and one whose findings
are not public yet waits for them.

No file written here names a person, a machine or a path of the machine (`private_text`).

The rule:
- a round counts when it was a round (`hunt explore` says so in its summary: the floor of programs
  in their edition, every family, every edition, no error) and triage found no High finding in it;
- a High finding (a confirmed finding of severity High or Critical, or a lane S P0) resets both
  counters, the rounds' and the sweeps'; a Medium or Low finding does not;
- a run with findings not yet triaged is `pending`, and counts as a reset until it is triaged:
  the counters never run ahead of triage. This holds for a run that was not a round too (its
  `round` column is `no`): a finding is never hidden because the run was not a round. Triage
  makes such a run `high` (a reset) or `invalid`, never a round;
- a run with no finding that was not a round (`invalid`) is listed and skipped: it neither counts
  nor resets;
- an environment failure is never counted as a round. A run that ended in an environment error
  (`hunt explore`'s preflight, or any environment error in a native leg) and found nothing is
  never recorded: `record` refuses it. One that also found something is recorded as a `pending`
  run that is not a round, so its findings still reset the counters;
- a sweep names its legs (`--legs interpreter=ran,native=skipped,...`): the interpreter and
  native parity always, and any other leg the sweep defines. A sweep with a leg not run is
  `partial`: it never counts as clean, and triage cannot make it clean (a High still resets).
  A partial sweep also ends the run of clean sweeps: "the last 2 sweeps" are the newest 2, so
  two clean sweeps count only when no partial sweep came after them (the rounds are not reset);
- per cluster, a High finding resets only its clusters' counters (a pending round resets every
  cluster's); the rule applies to the overall counters.

The quiet period may start (items 2 and 3 of G8's saturation) when the overall round counter reaches
`ROUNDS_NEEDED` and the last `SWEEPS_NEEDED` sweeps, with no High, are at least `SWEEP_GAP_DAYS`
apart. Items 1 (coverage) and 4 (fixes and their reproducers) are not in this file.
"""

import datetime
import getpass
import hashlib
import json
import os
import re
import socket

ROUNDS_NEEDED = 14
SWEEPS_NEEDED = 2
SWEEP_GAP_DAYS = 7
# The clusters of the hunt's coverage gaps, and `other`.
CLUSTERS = ("handlers", "deadlines", "verifier", "authority", "function-values", "loops",
            "numerics", "other")
# A family's cluster: the gap it was built for, or the closest one for the older families. Triage
# may name other clusters for a finding.
FAMILY_CLUSTER = {
    "T": "handlers", "H": "handlers", "K": "handlers", "E": "handlers",
    "W": "deadlines", "X": "deadlines",
    "F": "verifier", "Q": "verifier", "V": "verifier",
    "N": "authority", "A": "authority", "B": "authority", "D": "authority", "Y": "authority",
    "G": "function-values", "Z": "function-values",
    "L": "loops",
    "M": "numerics",
}
SEVERITIES = ("critical", "high", "medium", "low", "none")
HIGH = ("critical", "high")
STATUSES = ("clean", "pending", "high", "no-high", "partial", "invalid")
# `round`: `yes` or `no` for a run of `hunt explore` (whether it was a round), `-` for a sweep.
COLUMNS = ("kind", "date", "seed", "tip", "programs", "in_edition", "round", "status", "findings",
           "severity", "clusters", "legs", "report", "note", "rounds", "sweeps", "rule",
           "by_cluster")
# The legs every sweep runs; a sweep may define more (`parse_legs`).
REQUIRED_LEGS = ("interpreter", "native")
LEG_STATES = ("ran", "skipped", "running")
KIND_ROUND, KIND_SWEEP = "round", "sweep"


# An absolute or home path, and an e-mail address.
PATH_TEXT = re.compile(r"(?:^|[\s\"'`(=:,])(?:~?/[\w.@-]+|[A-Za-z]:\\)")
MAIL_TEXT = re.compile(r"[\w.+-]+@[\w-]+\.\w")


def private_text(text):
    """Why `text` may not be written to the counters or to a record: a path of the machine, an
    e-mail address, or the machine's or the user's name; or None."""
    if PATH_TEXT.search(text):
        return "an absolute path"
    if MAIL_TEXT.search(text):
        return "an e-mail address"
    host = socket.gethostname()
    try:
        user = getpass.getuser()
    except (OSError, KeyError):
        user = ""
    for what, name in (("the machine's name", host), ("the machine's name", host.split(".")[0]),
                       ("the user's name", user)):
        if len(name) > 3 and re.search(rf"(?<!\w){re.escape(name)}(?!\w)", text, re.I):
            return what
    return None


def refuse_private(cells, where):
    """Stops when a value of `cells`, {name: text}, holds private text."""
    for name, text in cells.items():
        why = private_text(str(text))
        if why:
            raise SystemExit(f"{where}: {name} holds {why}, which is never written there")


def cluster_of(family):
    return FAMILY_CLUSTER.get(family, "other")


def _clean(text):
    return " ".join(str(text).replace("\t", " ").split())


def read(path):
    """The rows of the file, as dicts; an absent file has none. A file whose header is not
    `COLUMNS` is refused, never rewritten."""
    if not os.path.exists(path):
        return []
    with open(path, encoding="utf-8") as f:
        lines = [line.rstrip("\n") for line in f if line.strip()]
    if not lines:
        return []
    if tuple(lines[0].split("\t")) != COLUMNS:
        raise SystemExit(f"{path}: not a saturation file (header {lines[0]!r})")
    rows = []
    for n, line in enumerate(lines[1:], 2):
        cells = line.split("\t")
        if len(cells) != len(COLUMNS):
            raise SystemExit(f"{path}:{n}: {len(cells)} cells, not {len(COLUMNS)}")
        rows.append(dict(zip(COLUMNS, cells)))
    return rows


def parse_legs(text):
    """`interpreter=ran,native=skipped,...` as an ordered dict. Every leg of `REQUIRED_LEGS` must
    be named, and each state is one of `LEG_STATES`; a leg not named is refused, never assumed
    run."""
    legs = {}
    for part in [p.strip() for p in text.split(",") if p.strip()]:
        name, sep, state = part.partition("=")
        name, state = name.strip(), state.strip()
        if not sep or not name or state not in LEG_STATES:
            raise SystemExit(f"leg {part!r}: write NAME=STATE, STATE one of "
                             f"{', '.join(LEG_STATES)}")
        if name in legs:
            raise SystemExit(f"leg {name} is named twice")
        legs[name] = state
    missing = [leg for leg in REQUIRED_LEGS if leg not in legs]
    if missing:
        raise SystemExit(f"a sweep names every required leg; missing: {', '.join(missing)} "
                         f"(required: {', '.join(REQUIRED_LEGS)})")
    return legs


def legs_text(legs):
    return ",".join(f"{k}={v}" for k, v in legs.items())


def partial(row):
    """Whether a sweep's row has a leg that did not run."""
    if row["kind"] != KIND_SWEEP:
        return False
    if row.get("legs", "-") in ("", "-"):
        return True  # a sweep with no legs recorded is never taken as complete
    return any(v != "ran" for v in parse_legs(row["legs"]).values())


def _resets(row):
    """The clusters a row resets: every one for a pending round, its clusters for a High, and
    none otherwise. `None` when the row neither counts nor resets the rounds (`invalid`,
    `partial`); a partial sweep still ends the run of clean sweeps (`recompute`)."""
    if row["status"] in ("invalid", "partial"):
        return None
    if row["status"] == "pending":
        return set(CLUSTERS)
    if row["status"] == "high":
        named = {c for c in row["clusters"].split(",") if c and c != "-"}
        return named or set(CLUSTERS)
    return set()


def _order(rows):
    return sorted(rows, key=lambda r: (r["date"], r["kind"] == KIND_SWEEP))


def recompute(rows):
    """Sorts the rows by date (a round before a sweep of its date) and fills the counter columns
    of each from the rows up to it: `rounds`, `sweeps`, `rule` and `by_cluster`."""
    rows = _order(rows)
    rounds, sweeps = 0, []
    by = {c: [0, 0] for c in CLUSTERS}
    for r in rows:
        resets = _resets(r)
        if r["status"] == "partial":
            # Not a clean sweep, so the newest sweeps are not clean: the clean ones before it
            # are no longer "the last" sweeps.
            sweeps = []
            for c in CLUSTERS:
                by[c][1] = 0
        if resets is not None:
            if r["status"] in ("pending", "high"):
                rounds, sweeps = 0, []
                for c in resets:
                    by[c] = [0, 0]
            if r["status"] in ("clean", "no-high"):
                if r["kind"] == KIND_ROUND:
                    # A run that was not a round never counts (triage makes it `invalid`, so this
                    # only guards a hand-edited file).
                    if r.get("round") != "no":
                        rounds += 1
                        for c in CLUSTERS:
                            by[c][0] += 1
                else:
                    sweeps.append(r["date"])
                    for c in CLUSTERS:
                        by[c][1] += 1
            # A High in another cluster does not reset these, but no counter of a cluster may
            # run past the overall one's last reset of it: nothing more to do.
        r["rounds"] = str(rounds)
        r["sweeps"] = str(len(sweeps))
        r["rule"] = "holds" if rule_holds(rounds, sweeps) else "no"
        r["by_cluster"] = ",".join(f"{c}={by[c][0]}/{by[c][1]}" for c in CLUSTERS)
    return rows


def rule_holds(rounds, sweep_dates):
    """Items 2 and 3 of G8's saturation: enough clean rounds, and the last sweeps far enough
    apart."""
    if rounds < ROUNDS_NEEDED or len(sweep_dates) < SWEEPS_NEEDED:
        return False
    last = [datetime.date.fromisoformat(d) for d in sweep_dates[-SWEEPS_NEEDED:]]
    return all((b - a).days >= SWEEP_GAP_DAYS for a, b in zip(last, last[1:]))


def render(rows):
    out = ["\t".join(COLUMNS)]
    for r in recompute(rows):
        out.append("\t".join(_clean(r.get(c, "")) or "-" for c in COLUMNS))
    return "\n".join(out) + "\n"


def write(path, rows):
    """Writes the file whole, through a temporary file, so a reader never sees half of it: outside
    every Git repository, and with nothing private in it."""
    from .explore import outside_repository
    outside_repository(path)
    for r in rows:
        refuse_private({c: r.get(c, "") for c in COLUMNS}, f"the {r['kind']} of {r['date']}")
    text = render(rows)
    tmp = f"{path}.tmp{os.getpid()}"
    with open(tmp, "w", encoding="utf-8") as f:
        f.write(text)
    os.replace(tmp, path)
    return text


def round_row(summary):
    """The row of one `hunt explore` summary."""
    if summary.get("kind") != "una.hunt.explore/1":
        raise SystemExit("not a summary of `hunt explore`")
    if summary.get("verdict") == "DRY-RUN":
        raise SystemExit("a dry run is not a round, and is never recorded")
    env = summary.get("environment_errors") or []
    environment = summary.get("verdict") == "ENVIRONMENT" or bool(env)
    findings = summary.get("findings", [])
    # An environment failure is never a round, and a run with its native sample off never is
    # either, whatever the summary's `round` says.
    is_round = (bool(summary.get("round")) and not environment
                and summary.get("native_sample") is not False)
    # A run that left out a family registered in `hunt/families` (one its `explore` did not run,
    # or one registered since) is not a round either: G8 needs every family.
    from .explore import families as registered
    left_out = sorted(set(registered()) - set(summary.get("families") or []))
    if left_out:
        is_round = False
    if environment and not findings:
        first = env[0] if env else "the run ended in an environment error"  # printed, not kept
        raise SystemExit(f"the run of {summary.get('date')} ended in an environment error, so it "
                         f"is not a round and is never recorded ({len(env) or 1} errors; first: "
                         f"{first})")
    # A problem's text can name a path of the machine: the row then says only that there was one.
    said = ["a problem of the environment" if private_text(p) else p
            for p in summary.get("round_problems", [])]
    why_not = "; ".join(said
                        + ([f"families left out: {', '.join(left_out)}"] if left_out else [])) or (
        "an environment error" if environment else "not a round")
    if findings:
        # A finding is never hidden: the run is pending, a reset until triage, even when the run
        # was not a round (an environment error in one leg, or any other problem).
        status = "pending"
        note = "findings to triage" + ("" if is_round else f"; not a round: {why_not}")
    elif not is_round:
        status, note = "invalid", why_not
    else:
        status, note = "clean", ""
    clusters = sorted({cluster_of(f.get("family", "")) for f in findings})
    return {"kind": KIND_ROUND, "date": summary["date"], "seed": str(summary["seed"]),
            "tip": summary.get("tip") or "-", "programs": str(summary["plan"]["programs"]),
            "in_edition": str(summary.get("judged", {}).get("in_edition", 0)),
            "round": "yes" if is_round else "no", "status": status,
            "findings": str(len(findings)), "severity": "-",
            "clusters": ",".join(clusters) or "-", "legs": "-", "report": "-", "note": note}


def record(rows, row):
    """Adds a round's row. One round per date, and a seed used once: a second run of a date, or a
    seed already counted, is refused (a fresh seed is part of the rule)."""
    for r in rows:
        if r["kind"] == KIND_ROUND and r["date"] == row["date"]:
            raise SystemExit(f"a round of {row['date']} is already recorded")
        if (r["kind"] == KIND_ROUND and r["seed"] == row["seed"] and r["status"] != "invalid"
                and r.get("round") != "no"):
            raise SystemExit(f"seed {row['seed']} was already used on {r['date']}: not fresh")
    return rows + [row]


def find(rows, kind, date, report=""):
    """The one row of `kind` on `date`; for a sweep, `report` picks among several of one date
    (two sweeps may end on one day), and is needed when there are several."""
    hits = [r for r in rows if r["kind"] == kind and r["date"] == date
            and (not report or r.get("report") == report)]
    if not hits:
        raise SystemExit(f"no {kind} of {date}" + (f" with report {report}" if report else ""))
    if len(hits) > 1:
        raise SystemExit(f"{len(hits)} {kind}s of {date}: name one with --report ("
                         + ", ".join(r.get("report", "-") for r in hits) + ")")
    return hits[0]


def triage(rows, kind, date, severity, clusters=None, note="", report=""):
    """Sets the severity triage gave the worst confirmed finding of a pending row: a High or
    Critical makes it `high`, which resets the counters; any other severity `no-high`, or
    `invalid` for a run that was not a round (its `round` is `no`), which never counts."""
    if severity not in SEVERITIES:
        raise SystemExit(f"severity must be one of {', '.join(SEVERITIES)}")
    r = find(rows, kind, date, report)
    if r["status"] == "invalid":
        raise SystemExit(f"the {kind} of {date} was not a round; it has nothing to triage")
    if partial(r) and severity not in HIGH:
        raise SystemExit(f"the sweep of {date} is partial ({r['legs']}): a leg did not run, so "
                         "it never counts as clean; only a High may be recorded against it")
    r["severity"] = severity
    not_round = r["kind"] == KIND_ROUND and r.get("round") == "no"
    r["status"] = "high" if severity in HIGH else "invalid" if not_round else "no-high"
    if clusters:
        bad = sorted(set(clusters) - set(CLUSTERS))
        if bad:
            raise SystemExit(f"unknown clusters {', '.join(bad)}; known: {', '.join(CLUSTERS)}")
        r["clusters"] = ",".join(sorted(clusters))
    if note:
        r["note"] = note
    return rows


def sweep(rows, date, severity, legs, clusters=(), report="", note=""):
    """Adds an adversarial sweep with the worst severity it confirmed and its legs
    (`parse_legs`). A sweep with a leg not run is `partial`, unless it found a High, which
    resets the counters whatever its legs."""
    datetime.date.fromisoformat(date)
    legs = parse_legs(legs) if isinstance(legs, str) else legs
    if severity not in SEVERITIES:
        raise SystemExit(f"severity must be one of {', '.join(SEVERITIES)}")
    bad = sorted(set(clusters) - set(CLUSTERS))
    if bad:
        raise SystemExit(f"unknown clusters {', '.join(bad)}")
    if not report:
        raise SystemExit("a sweep names where its report is filed (--report)")
    if any(r["kind"] == KIND_SWEEP and r.get("report") == report for r in rows):
        raise SystemExit(f"the sweep {report} is already recorded")
    return rows + [{"kind": KIND_SWEEP, "date": date, "seed": "-", "tip": "-", "programs": "-",
                    "in_edition": "-", "round": "-",
                    "status": ("high" if severity in HIGH else
                               "partial" if any(v != "ran" for v in legs.values()) else
                               "no-high"),
                    "findings": "-", "severity": severity,
                    "clusters": ",".join(sorted(clusters)) or "-", "legs": legs_text(legs),
                    "report": report, "note": note}]


def update_legs(rows, date, legs, report=""):
    """Records the end of a sweep's legs that were `running`: each may become `ran` or
    `skipped`. A leg already `ran` or `skipped` is final, and no leg may be added or dropped, so
    a skipped leg can never be turned into a clean sweep; running it again is a new sweep. The
    sweep is `no-high` once every leg ran and its severity is not High, else it stays as it is."""
    r = find(rows, KIND_SWEEP, date, report)
    old = parse_legs(r["legs"])
    new = parse_legs(legs) if isinstance(legs, str) else legs
    if set(new) != set(old):
        raise SystemExit(f"the sweep of {date} has the legs {', '.join(old)}; a leg is never "
                         "added or dropped after the fact")
    for leg, state in new.items():
        if old[leg] != "running" and state != old[leg]:
            raise SystemExit(f"leg {leg} of the sweep of {date} is {old[leg]}, which is final")
    r["legs"] = legs_text({k: new[k] for k in old})
    if r["status"] != "high":
        r["status"] = "partial" if partial(r) else "no-high"
    return rows


def counters(rows):
    """The counters after the last row, overall and per cluster."""
    rows = recompute(rows)
    rounds = int(rows[-1]["rounds"]) if rows else 0
    sweep_dates = []
    for r in rows:
        if r["status"] in ("pending", "high", "partial"):
            sweep_dates = []
        elif r["kind"] == KIND_SWEEP and r["status"] == "no-high":
            sweep_dates.append(r["date"])
    by = {}
    if rows:
        for item in rows[-1]["by_cluster"].split(","):
            c, v = item.split("=")
            a, b = v.split("/")
            by[c] = {"rounds": int(a), "sweeps": int(b)}
    return {"rounds": rounds, "sweeps": len(sweep_dates), "sweep_dates": sweep_dates,
            "rule_items_2_3": rule_holds(rounds, sweep_dates),
            "needed": {"rounds": ROUNDS_NEEDED, "sweeps": SWEEPS_NEEDED,
                       "sweep_gap_days": SWEEP_GAP_DAYS},
            "pending": [r["date"] for r in rows if r["status"] == "pending"],
            "invalid": [r["date"] for r in rows if r["status"] == "invalid"],
            "partial_sweeps": [r["date"] for r in rows if r["status"] == "partial"],
            "by_cluster": by}


def record_doc(row, log, findings=()):
    """The record of one triaged round or sweep that ADR 0144 G8 commits: `row` is its row, `log`
    the bytes of its log (a round's summary.json, a sweep's report), and `findings` the (severity,
    triage reference) of each of its findings, false alarms (`none`) included. It says nothing of
    what a finding is."""
    if row["status"] == "pending":
        raise SystemExit(f"the {row['kind']} of {row['date']} has findings not yet triaged: no "
                         "record of it is written before triage")
    doc = {"schema": "una.hunt.record/1", "kind": row["kind"], "date": row["date"],
           "status": row["status"], "clusters": row["clusters"], "legs": row["legs"],
           "counters": {"rounds": int(row["rounds"]), "sweeps": int(row["sweeps"]),
                        "by_cluster": row["by_cluster"], "rule_items_2_3": row["rule"]},
           "findings": [{"severity": s, "triage": ref} for s, ref in findings],
           "log_sha256": hashlib.sha256(log).hexdigest()}
    if row["kind"] == KIND_ROUND:
        summary = json.loads(log)
        if (summary.get("date"), str(summary.get("seed"))) != (row["date"], row["seed"]):
            raise SystemExit("the log is not the summary.json of this round")
        if len(findings) != len(summary.get("findings", [])):
            raise SystemExit(f"the round has {len(summary.get('findings', []))} findings: name the "
                             "severity and the triage reference of each (--finding)")
        if not re.fullmatch(r"[0-9a-f]{40}", row["tip"]):
            raise SystemExit("the round names no full commit (`explore --tip`): a record needs one")
        by_edition, by_family = {}, {}
        for key, n in summary["judged"]["by_family_edition"].items():
            family, edition = key.split(" ")
            by_edition[edition] = by_edition.get(edition, 0) + n
            by_family[family] = by_family.get(family, 0) + n
        doc.update(seed=row["seed"], tip=row["tip"], round=row["round"],
                   programs={"judged": summary["judged"]["in_edition"], "by_edition": by_edition,
                             "by_family": by_family})
    if findings:
        worst = min((s for s, _ in findings), key=SEVERITIES.index)
        if worst != row["severity"]:
            raise SystemExit(f"the worst finding named is {worst}, and triage recorded "
                             f"{row['severity']}")
    refuse_private({"the record": json.dumps(doc)}, f"the {row['kind']} of {row['date']}")
    return doc


def parse_finding(text):
    severity, sep, ref = text.partition("=")
    if not sep or severity not in SEVERITIES or not ref.strip():
        raise SystemExit(f"finding {text!r}: write SEVERITY=REFERENCE, SEVERITY one of "
                         f"{', '.join(SEVERITIES)}")
    return severity, ref.strip()


def add_parser(sub):
    sp = sub.add_parser("saturation", help="the saturation counters (ADR 0144, G8)")
    ss = sp.add_subparsers(dest="action", required=True)
    rec = ss.add_parser("record", help="add a round from a `hunt explore` summary.json")
    rec.add_argument("--summary", required=True)
    tri = ss.add_parser("triage", help="set the severity of a round's or a sweep's findings")
    tri.add_argument("--kind", choices=(KIND_ROUND, KIND_SWEEP), default=KIND_ROUND)
    tri.add_argument("--date", required=True)
    tri.add_argument("--severity", required=True, choices=SEVERITIES)
    tri.add_argument("--clusters", default="")
    tri.add_argument("--note", default="")
    tri.add_argument("--report", default="", help="the sweep, when a date has several")
    sw = ss.add_parser("sweep", help="add an adversarial sweep")
    sw.add_argument("--date", required=True)
    sw.add_argument("--severity", required=True, choices=SEVERITIES)
    sw.add_argument("--legs", required=True,
                    help="the sweep's legs and their states, e.g. interpreter=ran,native=skipped; "
                         f"{', '.join(REQUIRED_LEGS)} always, and any other leg it defines")
    sw.add_argument("--clusters", default="")
    sw.add_argument("--report", required=True,
                    help="where the sweep's report is filed (a path or a card), its identity")
    sw.add_argument("--note", default="")
    lg = ss.add_parser("legs", help="record the end of a sweep's running legs")
    lg.add_argument("--date", required=True)
    lg.add_argument("--legs", required=True)
    lg.add_argument("--report", default="", help="the sweep, when a date has several")
    ex = ss.add_parser("export", help="write the record of a triaged round or sweep, to commit "
                       "under docs/validation/hunt/ once its findings are public")
    ex.add_argument("--kind", choices=(KIND_ROUND, KIND_SWEEP), default=KIND_ROUND)
    ex.add_argument("--date", required=True)
    ex.add_argument("--log", required=True, help="the round's summary.json, or the sweep's report")
    ex.add_argument("--finding", action="append", default=[], metavar="SEVERITY=REFERENCE",
                    help="one for each finding: its severity and its triage reference")
    ex.add_argument("--report", default="", help="the sweep, when a date has several")
    ex.add_argument("--out", required=True, help="the record's file, outside every repository")
    ss.add_parser("show", help="print the counters")
    for p in (rec, tri, sw, lg, ex, ss.choices["show"]):
        p.add_argument("--tsv", required=True, help="the counters file")
    for p in (rec, tri, sw, lg):
        p.add_argument("--dry-run", action="store_true",
                       help="print the file as it would be, and write nothing")
    return sp


def main(a):
    rows = read(a.tsv)
    if a.action == "show":
        print(json.dumps(counters(rows), indent=1, sort_keys=True))
        return 0
    if a.action == "export":
        from .explore import outside_repository
        outside_repository(a.out)
        with open(a.log, "rb") as f:
            doc = record_doc(find(recompute(rows), a.kind, a.date, a.report), f.read(),
                             [parse_finding(t) for t in a.finding])
        with open(a.out, "x", encoding="utf-8") as f:
            json.dump(doc, f, indent=1, sort_keys=True)
            f.write("\n")
        print(f"wrote {a.out}: read it, and commit it under docs/validation/hunt/ only when every "
              "finding it names is public")
        return 0
    if a.action == "record":
        with open(a.summary, encoding="utf-8") as f:
            rows = record(rows, round_row(json.load(f)))
    elif a.action == "legs":
        rows = update_legs(rows, a.date, a.legs, a.report)
    elif a.action == "triage":
        rows = triage(rows, a.kind, a.date, a.severity,
                      [c for c in a.clusters.split(",") if c], a.note, a.report)
    else:
        rows = sweep(rows, a.date, a.severity, a.legs, [c for c in a.clusters.split(",") if c],
                     a.report, a.note)
    if a.dry_run:
        print(render(rows), end="")
    else:
        write(a.tsv, rows)
    print(json.dumps(counters(rows), indent=1, sort_keys=True))
    return 0
