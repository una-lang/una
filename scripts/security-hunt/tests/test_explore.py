"""Tests of the exploratory run and its saturation counters (#2907) that need no compiler.

    cd scripts/security-hunt && python3 -m unittest tests.test_explore
"""

import datetime
import hashlib
import io
import json
import os
import socket
import sys
import tempfile
import unittest
from collections import Counter
from contextlib import redirect_stdout
from unittest import mock

sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))

from hunt import __main__ as cli  # noqa: E402
from hunt import explore, saturation, una  # noqa: E402
from hunt.families import OPERATORS, family_of  # noqa: E402


def summary(day, seed, round_=True, findings=(), problems=()):
    return {"kind": explore.KIND, "date": day, "seed": seed, "tip": "abc", "verdict": "CLEAN",
            "plan": {"programs": 7061}, "judged": {"in_edition": 7001}, "round": round_,
            "round_problems": list(problems), "findings": [{"family": f} for f in findings],
            "families": explore.families()}


FULL = "interpreter=ran,native=ran"


def days(start, n):
    d = datetime.date.fromisoformat(start)
    return [(d + datetime.timedelta(days=i)).isoformat() for i in range(n)]


class Seeds(unittest.TestCase):
    def test_seed_is_fixed_by_the_date_and_fresh_each_day(self):
        d = datetime.date(2026, 12, 10)
        self.assertEqual(explore.seed_from_date(d), explore.seed_from_date(d))
        seeds = {explore.seed_from_date(d + datetime.timedelta(days=i)) for i in range(400)}
        self.assertEqual(len(seeds), 400)
        self.assertNotIn(767, seeds)
        self.assertTrue(all(0 <= s < 2 ** 64 for s in seeds))


class Plan(unittest.TestCase):
    def test_default_count_reaches_the_floor_over_every_family_and_edition(self):
        count = explore.default_count()
        progs = explore.programs(1, count)
        sub = explore._sub_programs(1, count)
        sizes = explore.plan_sizes(progs, sub)
        self.assertGreaterEqual(sizes["programs"], explore.MIN_PROGRAMS)
        live = Counter((family_of(p.op), p.edition) for ps in [progs, *sub.values()] for p in ps)
        for edition in explore.EDITIONS:
            self.assertGreaterEqual(sum(n for (_, e), n in live.items() if e == edition),
                                    explore.MIN_PER_EDITION)
        for key, floor in explore.gate_floors().items():
            self.assertGreaterEqual(live[key], floor, key)
        self.assertEqual(sorted(sizes["by_family"]), explore.families())
        self.assertEqual(sorted(sizes["by_edition"]), list(explore.EDITIONS))
        self.assertEqual({p.op for p in progs}, set(OPERATORS))
        self.assertEqual(len({p.name for p in progs}), len(progs))

    def test_programs_rebuild_from_their_seed(self):
        a = explore.programs(5, 2)
        b = explore.programs(5, 2)
        self.assertEqual([p.digest() for p in a], [p.digest() for p in b])
        self.assertNotEqual([p.digest() for p in a], [p.digest() for p in explore.programs(6, 2)])

    def test_edition_codes_mark_a_program_outside_its_edition(self):
        self.assertTrue(explore.outside_edition([["U7002", "una.toml", 4, 11]]))
        self.assertTrue(explore.outside_edition([["U4003", "src/a.una", 1, 1],
                                                 ["U7007", "src/a.una", 2, 1]]))
        self.assertFalse(explore.outside_edition([["U4003", "src/a.una", 1, 1]]))
        self.assertFalse(explore.outside_edition([]))
        # A probe of the edition gate expects the code: it is judged by it.
        self.assertFalse(explore.outside_edition([["U7002", "src/a.una", 1, 1]], ["U7002"]))

    def test_the_older_families_write_the_manifest_of_each_edition(self):
        """A 0.4 or 0.5 package described by `una.toml` is refused before any rule is checked, so
        no program of it would count for a round."""
        for op in ("T1", "B1", "Q1", "O1"):
            for edition, manifest in (("0.3", "una.toml"), ("0.4", "ita.una"), ("0.5", "ita.una")):
                files = OPERATORS[op](7, edition).files
                self.assertIn(manifest, files)
                self.assertEqual(len({"una.toml", "ita.una"} & set(files)), 1)
        text = una.ita_una("hunt", "0.4", entry="app.main", grants=["console", "keys:keys.toml"])
        self.assertIn('  grants\n    console\n    keys "keys.toml"\n', text)
        with self.assertRaises(ValueError):
            una.ita_una("hunt", "0.4", entry="app.main", grants=["net:https://example.org"])
        self.assertEqual(una.binding_words("  let a = 1\n  let edit b = 2\n-- let c\n"),
                         "  const a = 1\n  var b = 2\n-- let c\n")

    @staticmethod
    def full():
        """The families, and a count of judged programs that is over every floor."""
        fams = explore.families()
        return fams, {(f, ed): 3000 for f in fams for ed in explore.EDITIONS}

    def test_a_round_has_what_the_gate_runs(self):
        """ADR 0144, G8: 2,000 programs in each edition, and of each family, in each edition, at
        least as many as the gate runs."""
        fams, live = self.full()
        legs = {"native": True, "recheck": True}
        for (family, edition), floor in explore.gate_floors().items():
            low = dict(live, **{})
            low[(family, edition)] = floor - 1
            problems = explore.round_problems(low, 70000, [], fams, **legs)
            self.assertTrue(any(f"{family} in {edition} ({floor - 1} of {floor})" in p
                                for p in problems), (family, edition))
        thin = {k: n if k[1] != "0.5" else 1999 if k[0] == "T" else 0 for k, n in live.items()}
        self.assertTrue(any("edition 0.5: 1999" in p for p in
                            explore.round_problems(thin, 70000, [], fams, **legs)))

    def test_a_near_miss_of_a_trusted_name_is_never_the_name_itself(self):
        """T3's space at the end is a different name in `una.toml`, and none in `ita.una`."""
        variants = {e: {OPERATORS["T3"](seed, e).variant for seed in range(200)}
                    for e in explore.EDITIONS}
        self.assertEqual(variants["0.3"] - variants["0.4"], {"trailing-space"})
        self.assertEqual(variants["0.4"], variants["0.5"])

    def test_round_problems(self):
        fams, live = self.full()
        legs = {"native": True, "recheck": True}
        self.assertEqual(explore.round_problems(live, 7000, [], fams, **legs), [])
        self.assertTrue(explore.round_problems(live, 6999, [], fams, **legs))
        self.assertTrue(explore.round_problems(live, 7000, ["oracle x: unknown"], fams, **legs))
        self.assertTrue(any("families" in p for p in
                            explore.round_problems(live, 7000, [], fams + ["ZZ"], **legs)))
        no05 = {k: v for k, v in live.items() if k[1] != "0.5"}
        self.assertTrue(any("0.5" in p for p in
                            explore.round_problems(no05, 7000, [], fams, **legs)))

    def test_a_run_with_a_leg_off_is_not_a_round(self):
        """Review of #2907, Medium 2: `--no-native` turns a leg off, so the run is partial and
        never a round; so is a run with no re-check comparison. Neither may be left out by a
        caller that forgets it."""
        fams, live = self.full()
        off = explore.round_problems(live, 7000, [], fams, native=False, recheck=True)
        self.assertEqual(len(off), 1)
        self.assertIn("--no-native", off[0])
        off = explore.round_problems(live, 7000, [], fams, native=True, recheck=False)
        self.assertEqual(len(off), 1)
        self.assertIn("re-check", off[0])
        with self.assertRaises(TypeError):
            explore.round_problems(live, 7000, [], fams)

    def test_every_registered_family_is_expected_and_run(self):
        """Review 2 of #2907, Medium 1: a round's families are every family of every registry of
        `hunt/families`, family L (`LOOP_OPERATORS`, #2908) included, and the run runs each."""
        from hunt import families as registry
        names = [n for n, v in vars(registry).items()
                 if n.endswith("OPERATORS") and isinstance(v, dict)]
        self.assertIn("LOOP_OPERATORS", names)
        every = {family_of(op) for n in names for op in getattr(registry, n)}
        self.assertEqual(set(explore.families()), every)
        self.assertIn("L", explore.families())
        self.assertEqual(explore.unrun_families(), [])
        self.assertEqual(explore.run_families(), explore.families())

    def test_a_run_that_skips_a_family_is_not_a_round(self):
        """A run with programs of every family but L judged is not a round."""
        legs = {"native": True, "recheck": True}
        live = {(f, ed): 3000 for f in explore.families() for ed in explore.EDITIONS}
        self.assertEqual(explore.round_problems(live, 70000, [], explore.families(), **legs), [])
        no_l = {k: v for k, v in live.items() if k[0] != "L"}
        problems = explore.round_problems(no_l, 70000, [], explore.families(), **legs)
        self.assertTrue(any("families with no program" in p and "L" in p for p in problems))

    def test_a_family_registered_and_not_run_keeps_every_run_from_being_a_round(self):
        """A family registered in `hunt/families` later (as M, V, Z or A will be) and not wired
        here is expected at once, so no run is a round until its sub-run exists."""
        from hunt import families as registry
        self.assertNotIn("ZZ", explore.families())
        registry.LATER_OPERATORS = {"ZZ1": None}
        try:
            self.assertIn("ZZ", explore.families())
            self.assertEqual(explore.unrun_families(), ["ZZ"])
            live = {(f, ed): 3000 for f in explore.run_families() for ed in explore.EDITIONS}
            problems = explore.round_problems(live, 70000, [], explore.families(), native=True,
                                              recheck=True)
            self.assertTrue(any("does not run: ZZ" in p for p in problems))
            self.assertTrue(any("families with no program" in p and "ZZ" in p for p in problems))
        finally:
            del registry.LATER_OPERATORS
        self.assertEqual(explore.unrun_families(), [])

    def test_the_loop_sub_run_counts_its_programs_in_their_edition(self):
        """Family L's rows (`hunt loops` writes `reject.jsonl`) count by (family, edition); a
        row outside its edition or with no verdict does not."""
        with tempfile.TemporaryDirectory() as tmp:
            rows = [{"op": "L1", "edition": "0.5", "verdict": "rejected", "codes": [["U4003"]]},
                    {"op": "L4", "edition": "0.4", "verdict": "accepted", "codes": []},
                    {"op": "L2", "edition": "0.4", "verdict": "rejected", "codes": [["U7007"]]},
                    {"op": "L2", "edition": "0.5", "verdict": "timeout", "codes": []}]
            with open(os.path.join(tmp, "reject.jsonl"), "w", encoding="utf-8") as f:
                for r in rows:
                    f.write(json.dumps(r) + "\n")
            live = explore._sub_live(tmp)
        self.assertEqual(dict(live), {("L", "0.5"): 1, ("L", "0.4"): 1})

    def test_the_verified_sub_run_counts_a_known_gap_and_no_other_error(self):
        """A proven program of family V that the full check rejects by its known, open gap
        (`verified.KNOWN_REJECTED`) is judged in its edition; one with another code or of another
        form, or a twin of the form, is an error and does not count."""
        gap = {"op": "V3", "edition": "0.5", "class": "must-accept", "check": "error",
               "variant": "lambda-result", "full": {"codes": [["U5001", 1, 1]]}}
        rows = [gap, dict(gap, full={"codes": [["U5002", 1, 1]]}), dict(gap, variant="other"),
                dict(gap, **{"class": "must-reject", "variant": "lambda-result-twin"}),
                dict(gap, error="stopped")]
        for row, count in zip(rows, (1, 0, 0, 0, 0)):
            with tempfile.TemporaryDirectory() as tmp:
                with open(os.path.join(tmp, "verified.jsonl"), "w", encoding="utf-8") as f:
                    f.write(json.dumps(row) + "\n")
                self.assertEqual(sum(explore._sub_live(tmp).values()), count, row)

    def test_dry_run_writes_the_manifest_and_runs_nothing(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = os.path.join(tmp, "run")
            with redirect_stdout(io.StringIO()):
                code = cli.main(["explore", "--seed", "11", "--date", "2026-12-10", "--count",
                                 "1", "--workers", "2", "--out", out, "--dry-run"])
            self.assertEqual(code, 0)
            with open(os.path.join(out, "summary.json"), encoding="utf-8") as f:
                s = json.load(f)
            self.assertEqual(s["verdict"], "DRY-RUN")
            self.assertFalse(s["round"])
            self.assertIsNone(s["una"])
            self.assertEqual(s["workers"], 2)
            with open(os.path.join(out, "manifest.jsonl"), encoding="utf-8") as f:
                rows = [json.loads(line) for line in f]
            self.assertEqual({r["op"] for r in rows}, set(OPERATORS))
            self.assertEqual({r["edition"] for r in rows}, set(explore.EDITIONS))
            self.assertFalse(os.path.exists(os.path.join(out, "work")))
            # A dry run is never a round.
            with self.assertRaises(SystemExit):
                saturation.round_row(s)

    def test_workers_must_be_positive(self):
        with tempfile.TemporaryDirectory() as tmp:
            with self.assertRaises(SystemExit):
                cli.main(["explore", "--seed", "1", "--workers", "0", "--out",
                          os.path.join(tmp, "run"), "--dry-run"])

    def fake_una(self, tmp, development=True):
        """A stand-in for `una` that only answers `--version`, in its own directory."""
        d = os.path.join(tmp, "bin")
        os.makedirs(d)
        path = os.path.join(d, "una")
        dev = "\\ndevelopment build" if development else ""
        with open(path, "w", encoding="utf-8") as f:
            f.write(f'#!/bin/sh\nprintf "una 0.5.5\\neditions: 0.3, 0.4, 0.5{dev}\\n"\n')
        os.chmod(path, 0o755)
        return path

    def test_native_runtime_search(self):
        dev = "una 0.5.5\ndevelopment build"
        with tempfile.TemporaryDirectory() as tmp:
            una = self.fake_una(tmp)
            d = os.path.dirname(una)
            where, problem = explore.native_runtime(una, dev, {})
            self.assertIsNone(where)
            self.assertIn("libuna_rt.a", problem)
            self.assertIn("--no-native", problem)
            # A release build carries its runtime inside.
            self.assertEqual(explore.native_runtime(una, "una 0.5.5", {}), ("embedded", None))
            for place in (os.path.join(d, "lib"), d, os.path.join(tmp, "lib")):
                os.makedirs(place, exist_ok=True)
                rt = os.path.join(place, "libuna_rt.a")
                open(rt, "w").close()
                self.assertEqual(explore.native_runtime(una, dev, {}),
                                 (os.path.realpath(rt), None))
                os.remove(rt)
            # UNA_RT_LIB wins, and must name a file.
            named = os.path.join(tmp, "elsewhere.a")
            self.assertIn("not a file", explore.native_runtime(una, dev,
                                                               {"UNA_RT_LIB": named})[1])
            open(named, "w").close()
            self.assertEqual(explore.native_runtime(una, dev, {"UNA_RT_LIB": named}),
                             (os.path.realpath(named), None))

    def test_preflight_stops_before_any_program_runs(self):
        with tempfile.TemporaryDirectory() as tmp:
            una = self.fake_una(tmp)
            out = os.path.join(tmp, "run")
            old = os.environ.pop("UNA_RT_LIB", None)
            try:
                with redirect_stdout(io.StringIO()):
                    code = explore.run(una, out, 1, 1, datetime.date(2026, 12, 10))
            finally:
                if old is not None:
                    os.environ["UNA_RT_LIB"] = old
            self.assertEqual(code, explore.EXIT_ENVIRONMENT)
            with open(os.path.join(out, "summary.json"), encoding="utf-8") as f:
                s = json.load(f)
            self.assertEqual(s["verdict"], "ENVIRONMENT")
            self.assertTrue(s["environment_errors"])
            self.assertFalse(s["round"])
            for name in ("work", "reject.jsonl", "keep.jsonl", "oracle.jsonl", "timing"):
                self.assertFalse(os.path.exists(os.path.join(out, name)), name)
            with self.assertRaisesRegex(SystemExit, "environment error"):
                saturation.round_row(s)

    def test_environment_errors_of_a_native_leg(self):
        self.assertTrue(explore.environment_error(
            "native X-base: una build failed: the native runtime `libuna_rt.a` is not next to "
            "this development build of `una` (/x); a source build makes it"))
        self.assertTrue(explore.environment_error(
            "native X: una build failed: the runtime `/x/libuna_rt.a` lacks functions this `una` "
            "calls, so it is older than `una`"))
        self.assertFalse(explore.environment_error("native X: backend divergence: stdout"))
        self.assertFalse(explore.environment_error("oracle X: two runs of one variant differ"))

    def test_a_fresh_directory_only(self):
        with tempfile.TemporaryDirectory() as tmp:
            open(os.path.join(tmp, "x"), "w").close()
            with self.assertRaises(SystemExit):
                explore.run(None, tmp, 1, 1, datetime.date(2026, 12, 10), dry_run=True)

    def test_reproducer_rebuilds_its_program(self):
        p = OPERATORS["T1"](123, "0.3")
        f = {"name": p.name, "driver": "reject", "detail": "accepted"}
        with tempfile.TemporaryDirectory() as tmp:
            base = explore.reproducer(tmp, f, p, 99)
            with open(os.path.join(base, "repro.json"), encoding="utf-8") as fh:
                r = json.load(fh)
            self.assertEqual(r["digest"], p.digest())
            self.assertEqual(r["round_seed"], 99)
            self.assertIn(f"--seed {p.seed}", r["rebuild"])
            self.assertTrue(os.path.exists(os.path.join(base, r["package"], "una.toml")))
        md = explore.findings_md("2026-12-10", 99, [dict(f, family="T", edition="0.3",
                                                         reproducer="findings/x")])
        self.assertIn(p.name, md)


class Private(unittest.TestCase):
    """What the exploratory run and its counters write may be a security matter (SECURITY.md)."""

    def test_nothing_is_written_inside_a_repository(self):
        """Neither in the checkout nor in one of its worktrees, whose `.git` is a file, nor through
        a link that leads into one."""
        here = os.path.dirname(os.path.abspath(__file__))
        with self.assertRaisesRegex(SystemExit, "inside the Git repository"):
            explore.outside_repository(os.path.join(here, "not", "there"))
        with tempfile.TemporaryDirectory() as tmp:
            explore.outside_repository(os.path.join(tmp, "a", "b"))
            tree = os.path.join(tmp, "tree")
            os.makedirs(tree)
            with open(os.path.join(tree, ".git"), "w", encoding="utf-8") as f:
                f.write("gitdir: elsewhere\n")
            os.symlink(tree, os.path.join(tmp, "link"))
            for path in (tree, os.path.join(tree, "run"), os.path.join(tmp, "link", "run")):
                with self.assertRaises(SystemExit):
                    explore.outside_repository(path)
                with self.assertRaises(SystemExit):
                    explore.run(None, path, 1, 1, datetime.date(2026, 12, 10), dry_run=True)
                with self.assertRaises(SystemExit):
                    saturation.write(os.path.join(path, "s.tsv"), [])
            self.assertEqual(os.listdir(tree), [".git"])

    def test_a_finding_says_to_keep_it_private(self):
        p = OPERATORS["T1"](123, "0.3")
        f = {"name": p.name, "driver": "reject", "detail": "accepted", "family": "T",
             "edition": "0.3", "reproducer": "findings/x"}
        with tempfile.TemporaryDirectory() as tmp:
            base = explore.reproducer(tmp, f, p, 99)
            with open(os.path.join(base, "repro.json"), encoding="utf-8") as fh:
                texts = [json.load(fh)["private"], explore.findings_md("2026-12-10", 99, [f])]
        for text in texts:
            self.assertIn("Do not open a public card, pull request, discussion or comment", text)
            self.assertIn("SECURITY.md", text)
            self.assertNotIn("its own card", text)

    def test_the_counters_hold_no_path_person_or_machine(self):
        for text in ("no runtime in /Users/x/una", "~/runs/a", "see a.b+c@example.org",
                     f"on {socket.gethostname()}"):
            if len(socket.gethostname()) > 3 or "on " not in text:
                self.assertIsNotNone(saturation.private_text(text), text)
        for text in ("#2885", "interpreter=ran,native=ran", "T in 0.3 (3 of 4)", "2026-12-27",
                     "docs/validation/hunt/a.json", ""):
            self.assertIsNone(saturation.private_text(text), text)
        # A problem that names a path is kept as one with no path.
        row = saturation.round_row(summary("2027-01-01", 5, round_=False,
                                           problems=["no runtime next to `/opt/x/una`"]))
        self.assertIn("a problem of the environment", row["note"])
        self.assertNotIn("/opt", row["note"])
        with tempfile.TemporaryDirectory() as tmp:
            tsv = os.path.join(tmp, "s.tsv")
            with self.assertRaisesRegex(SystemExit, "an absolute path"):
                saturation.write(tsv, saturation.sweep([], "2027-01-02", "none", FULL,
                                                       report="/home/x/report"))
            self.assertFalse(os.path.exists(tsv))


class Records(unittest.TestCase):
    """The record that ADR 0144 G8 commits for each round and sweep."""

    TIP = "ab" * 20

    def row(self, findings=(), severity=None):
        s = dict(summary("2027-01-01", 5, findings=findings), tip=self.TIP)
        s["judged"] = {"in_edition": 12, "by_family_edition": {"T 0.3": 5, "T 0.4": 4, "N 0.4": 3}}
        rows = saturation.record([], saturation.round_row(s))
        if severity:
            rows = saturation.triage(rows, "round", "2027-01-01", severity)
        return saturation.recompute(rows)[0], json.dumps(s).encode()

    def test_a_clean_round(self):
        row, log = self.row()
        doc = saturation.record_doc(row, log)
        self.assertEqual((doc["seed"], doc["tip"], doc["findings"]), ("5", self.TIP, []))
        self.assertEqual(doc["programs"], {"judged": 12, "by_edition": {"0.3": 5, "0.4": 7},
                                           "by_family": {"T": 9, "N": 3}})
        self.assertEqual(doc["log_sha256"], hashlib.sha256(log).hexdigest())

    def test_nothing_before_triage_and_every_finding_named(self):
        with self.assertRaisesRegex(SystemExit, "not yet triaged"):
            saturation.record_doc(*self.row(["T"]))
        row, log = self.row(["T", "N"], "medium")
        with self.assertRaisesRegex(SystemExit, "2 findings"):
            saturation.record_doc(row, log, [("medium", "#1")])
        with self.assertRaisesRegex(SystemExit, "worst"):
            saturation.record_doc(row, log, [("high", "#1"), ("low", "#2")])
        doc = saturation.record_doc(row, log, [("medium", "#1"), ("none", "false alarm")])
        self.assertEqual(doc["findings"], [{"severity": "medium", "triage": "#1"},
                                           {"severity": "none", "triage": "false alarm"}])
        with self.assertRaises(SystemExit):
            saturation.record_doc(row, log.replace(b'"seed": 5', b'"seed": 6'),
                                  [("medium", "#1"), ("none", "x")])

    def test_the_command_writes_one_file_outside_every_repository(self):
        row, log = self.row()
        with tempfile.TemporaryDirectory() as tmp, redirect_stdout(io.StringIO()):
            tsv, src, out = (os.path.join(tmp, n) for n in ("s.tsv", "summary.json", "r.json"))
            with open(src, "wb") as f:
                f.write(log)
            cli.main(["saturation", "record", "--tsv", tsv, "--summary", src])
            args = ["saturation", "export", "--tsv", tsv, "--date", "2027-01-01", "--log", src]
            cli.main(args + ["--out", out])
            with open(out, encoding="utf-8") as f:
                self.assertEqual(json.load(f)["schema"], "una.hunt.record/1")
            with self.assertRaisesRegex(SystemExit, "inside the Git repository"):
                cli.main(args + ["--out", os.path.join(os.path.dirname(__file__), "r.json")])


class Counters(unittest.TestCase):
    def rows(self, n, start="2026-12-27"):
        rows = []
        for i, d in enumerate(days(start, n)):
            rows = saturation.record(rows, saturation.round_row(summary(d, 1000 + i)))
        return rows

    def test_clean_rounds_count(self):
        c = saturation.counters(self.rows(14))
        self.assertEqual(c["rounds"], 14)
        self.assertFalse(c["rule_items_2_3"])  # no sweep yet

    def test_rule_needs_two_sweeps_a_week_apart(self):
        rows = self.rows(14)
        rows = saturation.sweep(rows, "2027-01-02", "medium", FULL, ["deadlines"], "s1")
        rows = saturation.sweep(rows, "2027-01-06", "none", FULL, report="s2")
        self.assertFalse(saturation.counters(rows)["rule_items_2_3"])
        rows = saturation.sweep(rows, "2027-01-13", "low", FULL, report="s3")
        c = saturation.counters(rows)
        self.assertEqual(c["sweeps"], 3)
        self.assertTrue(c["rule_items_2_3"])

    def test_a_high_resets_both_counters_and_only_its_clusters(self):
        rows = self.rows(5)
        rows = saturation.sweep(rows, "2026-12-30", "none", FULL, report="s1")
        rows = saturation.record(rows, saturation.round_row(summary("2027-01-01", 77,
                                                                    findings=["T"])))
        c = saturation.counters(rows)
        self.assertEqual((c["rounds"], c["sweeps"]), (0, 0))  # pending counts as a reset
        self.assertEqual(c["pending"], ["2027-01-01"])
        rows = saturation.triage(rows, "round", "2027-01-01", "high")
        c = saturation.counters(rows)
        self.assertEqual((c["rounds"], c["sweeps"]), (0, 0))
        self.assertEqual(c["by_cluster"]["handlers"], {"rounds": 0, "sweeps": 0})
        self.assertEqual(c["by_cluster"]["deadlines"], {"rounds": 5, "sweeps": 1})
        rows = saturation.record(rows, saturation.round_row(summary("2027-01-02", 78)))
        self.assertEqual(saturation.counters(rows)["rounds"], 1)

    def test_a_medium_does_not_reset(self):
        rows = self.rows(3)
        rows = saturation.record(rows, saturation.round_row(summary("2027-01-01", 77,
                                                                    findings=["N"])))
        rows = saturation.triage(rows, "round", "2027-01-01", "medium")
        self.assertEqual(saturation.counters(rows)["rounds"], 4)

    def test_invalid_runs_neither_count_nor_reset(self):
        rows = self.rows(3)
        rows = saturation.record(rows, saturation.round_row(
            summary("2027-01-01", 77, round_=False, problems=["too few"])))
        c = saturation.counters(rows)
        self.assertEqual(c["rounds"], 3)
        self.assertEqual(c["invalid"], ["2027-01-01"])
        self.assertEqual(rows[-1]["round"], "no")
        with self.assertRaises(SystemExit):
            saturation.triage(rows, "round", "2027-01-01", "none")

    def test_findings_of_a_run_that_was_not_a_round_still_reset(self):
        """A run that was not a round is never counted, but its findings are never hidden: it is
        pending (a reset) until triage, and triage makes it `high` or `invalid`, never a round."""
        rows = self.rows(3)
        rows = saturation.record(rows, saturation.round_row(
            summary("2027-01-01", 77, round_=False, findings=["T"], problems=["too few"])))
        c = saturation.counters(rows)
        self.assertEqual((c["rounds"], c["pending"]), (0, ["2027-01-01"]))
        low = saturation.triage([dict(r) for r in rows], "round", "2027-01-01", "low")
        c = saturation.counters(low)
        self.assertEqual((c["rounds"], c["invalid"]), (3, ["2027-01-01"]))  # not counted
        high = saturation.triage([dict(r) for r in rows], "round", "2027-01-01", "high")
        self.assertEqual(saturation.counters(high)["rounds"], 0)

    def test_a_run_with_an_environment_error_is_never_recorded(self):
        s = summary("2027-01-01", 5)
        s["environment_errors"] = ["oracle X: the native runtime `libuna_rt.a` is not next to"]
        with self.assertRaisesRegex(SystemExit, "environment error"):
            saturation.round_row(s)
        s = summary("2027-01-01", 5)
        s["verdict"] = "ENVIRONMENT"
        with self.assertRaisesRegex(SystemExit, "never recorded"):
            saturation.round_row(s)

    def test_a_high_in_a_run_with_an_environment_error_still_resets(self):
        """Review of #2907, High 1: an environment error in one native leg must not hide the
        findings of the same run. The run is recorded as pending and not a round: it resets the
        counters until triage, a High keeps them reset, and it never counts as a round."""
        rows = self.rows(5)
        rows = saturation.sweep(rows, "2027-01-01", "none", FULL, report="s1")
        s = summary("2027-01-02", 77, round_=False, findings=["T", "V"],
                    problems=["1 environment errors in a native leg"])
        s["verdict"] = "ENVIRONMENT"
        s["environment_errors"] = ["oracle X: the native runtime `libuna_rt.a` is not next to"]
        row = saturation.round_row(s)
        self.assertEqual((row["status"], row["round"]), ("pending", "no"))
        self.assertIn("not a round", row["note"])
        rows = saturation.record(rows, row)
        c = saturation.counters(rows)
        self.assertEqual((c["rounds"], c["sweeps"], c["pending"]), (0, 0, ["2027-01-02"]))
        rows = saturation.triage(rows, "round", "2027-01-02", "high", ["handlers"])
        c = saturation.counters(rows)
        self.assertEqual((c["rounds"], c["sweeps"]), (0, 0))
        self.assertEqual(c["by_cluster"]["handlers"], {"rounds": 0, "sweeps": 0})
        rows = saturation.record(rows, saturation.round_row(summary("2027-01-03", 78)))
        self.assertEqual(saturation.counters(rows)["rounds"], 1)
        # The same run with "round" left true by a summary still is no round.
        s["round"] = True
        self.assertEqual(saturation.round_row(s)["round"], "no")

    def test_a_run_with_its_native_sample_off_is_never_a_round(self):
        """Review of #2907, Medium 2, at the counters: a summary of a `--no-native` run is
        `invalid`, even if it says it was a round."""
        s = summary("2027-01-01", 5)
        s["native_sample"] = False
        row = saturation.round_row(s)
        self.assertEqual((row["status"], row["round"]), ("invalid", "no"))
        rows = saturation.record(self.rows(2), row)
        self.assertEqual(saturation.counters(rows)["rounds"], 2)

    def test_sweeps_of_2026_12_10_and_their_legs(self):
        """#2885 skipped native parity: partial, never clean. #2913's native leg is running:
        partial until it ends, and clean only if it ran. Both are of 2026-12-10."""
        rows = self.rows(3, "2026-12-07")
        rows = saturation.sweep(rows, "2026-12-10", "none", "interpreter=ran,native=skipped",
                                report="#2885")
        c = saturation.counters(rows)
        self.assertEqual((c["sweeps"], c["partial_sweeps"]), (0, ["2026-12-10"]))
        self.assertEqual(c["rounds"], 3)  # partial: neither counts nor resets
        with self.assertRaisesRegex(SystemExit, "partial"):
            saturation.triage(rows, "sweep", "2026-12-10", "none")
        with self.assertRaisesRegex(SystemExit, "final"):
            saturation.update_legs(rows, "2026-12-10", "interpreter=ran,native=ran")
        rows = saturation.sweep(rows, "2026-12-10", "none", "interpreter=ran,native=running",
                                report="#2913")
        self.assertEqual(saturation.counters(rows)["sweeps"], 0)
        with self.assertRaisesRegex(SystemExit, "name one with --report"):
            saturation.update_legs(rows, "2026-12-10", "interpreter=ran,native=ran")
        with self.assertRaisesRegex(SystemExit, "added or dropped"):
            saturation.update_legs(rows, "2026-12-10", "interpreter=ran,native=ran,timing=ran",
                                   "#2913")
        with self.assertRaisesRegex(SystemExit, "final"):
            saturation.update_legs(rows, "2026-12-10", "interpreter=ran,native=ran", "#2885")
        rows = saturation.update_legs(rows, "2026-12-10", "interpreter=ran,native=ran", "#2913")
        c = saturation.counters(rows)
        self.assertEqual((c["sweeps"], c["sweep_dates"]), (1, ["2026-12-10"]))
        self.assertEqual(c["partial_sweeps"], ["2026-12-10"])
        with self.assertRaisesRegex(SystemExit, "already recorded"):
            saturation.sweep(rows, "2026-12-11", "none", FULL, report="#2885")

    def test_a_running_leg_that_ends_skipped_stays_partial(self):
        rows = saturation.sweep([], "2026-12-11", "none", "interpreter=ran,native=running",
                                report="s")
        rows = saturation.update_legs(rows, "2026-12-11", "interpreter=ran,native=skipped")
        self.assertEqual(rows[0]["status"], "partial")
        self.assertEqual(saturation.counters(rows)["sweeps"], 0)

    def test_a_sweep_names_every_required_leg_and_any_it_defines(self):
        with self.assertRaisesRegex(SystemExit, "native"):
            saturation.sweep([], "2026-12-11", "none", "interpreter=ran", report="s")
        with self.assertRaises(SystemExit):
            saturation.sweep([], "2026-12-11", "none", "interpreter=ran,native=maybe", report="s")
        rows = saturation.sweep([], "2026-12-11", "none",
                                "interpreter=ran,native=ran,timing=skipped", report="s")
        self.assertEqual(rows[0]["status"], "partial")
        rows = saturation.sweep([], "2026-12-11", "none",
                                "interpreter=ran,native=ran,timing=ran", report="s")
        self.assertEqual(rows[0]["status"], "no-high")

    def test_a_partial_sweep_breaks_the_last_two_sweeps(self):
        """Review of #2907, Medium 3: "the last 2 adversarial sweeps" are the newest 2. A
        partial sweep did not show that no High is left, so it ends the run of clean sweeps
        (the rounds are kept); two clean sweeps after it are needed again."""
        rows = self.rows(14, "2026-12-01")
        rows = saturation.sweep(rows, "2026-12-15", "none", FULL, report="a")
        rows = saturation.sweep(rows, "2026-12-22", "none", FULL, report="b")
        self.assertTrue(saturation.counters(rows)["rule_items_2_3"])
        rows = saturation.sweep(rows, "2026-12-29", "none", "interpreter=ran,native=skipped",
                                report="c")
        c = saturation.counters(rows)
        self.assertEqual((c["rounds"], c["sweeps"], c["sweep_dates"]), (14, 0, []))
        self.assertFalse(c["rule_items_2_3"])
        self.assertEqual(rows[-1]["rule"], "no")
        self.assertEqual(c["by_cluster"]["verifier"], {"rounds": 14, "sweeps": 0})
        rows = saturation.sweep(rows, "2027-01-05", "none", FULL, report="d")
        self.assertFalse(saturation.counters(rows)["rule_items_2_3"])
        rows = saturation.sweep(rows, "2027-01-12", "none", FULL, report="e")
        c = saturation.counters(rows)
        self.assertEqual(c["sweep_dates"], ["2027-01-05", "2027-01-12"])
        self.assertTrue(c["rule_items_2_3"])

    def test_a_high_in_a_partial_sweep_still_resets(self):
        rows = self.rows(4, "2026-12-01")
        rows = saturation.sweep(rows, "2026-12-10", "high", "interpreter=ran,native=skipped",
                                ["verifier"], "s")
        self.assertEqual(saturation.counters(rows)["rounds"], 0)

    def test_a_date_and_a_seed_once(self):
        rows = self.rows(2)
        with self.assertRaises(SystemExit):
            saturation.record(rows, saturation.round_row(summary("2026-12-27", 5)))
        with self.assertRaises(SystemExit):
            saturation.record(rows, saturation.round_row(summary("2027-02-01", 1000)))

    def test_file_round_trip_and_cli(self):
        with tempfile.TemporaryDirectory() as tmp:
            tsv = os.path.join(tmp, "saturation.tsv")
            s = os.path.join(tmp, "summary.json")
            with open(s, "w", encoding="utf-8") as f:
                json.dump(summary("2026-12-27", 1), f)
            with redirect_stdout(io.StringIO()):
                cli.main(["saturation", "record", "--tsv", tsv, "--summary", s, "--dry-run"])
            self.assertFalse(os.path.exists(tsv))
            with redirect_stdout(io.StringIO()):
                cli.main(["saturation", "record", "--tsv", tsv, "--summary", s])
                cli.main(["saturation", "sweep", "--tsv", tsv, "--date", "2026-12-28",
                          "--severity", "none", "--legs", FULL, "--report", "sweep-a"])
            rows = saturation.read(tsv)
            self.assertEqual([r["kind"] for r in rows], ["round", "sweep"])
            self.assertEqual((rows[-1]["rounds"], rows[-1]["sweeps"]), ("1", "1"))
            with open(tsv, encoding="utf-8") as f:
                self.assertTrue(f.readline().startswith("kind\tdate\tseed"))
            with open(tsv, "w", encoding="utf-8") as f:
                f.write("not\ta\tsaturation\tfile\n")
            with self.assertRaises(SystemExit):
                saturation.read(tsv)

    def test_a_summary_that_leaves_out_a_registered_family_is_not_a_round(self):
        """A summary whose `families` lacks a registered family (L, from a run before it was
        wired, or a hand-edited one) never counts, whatever its `round` says."""
        s = summary("2026-12-27", 1)
        s["families"] = [f for f in explore.families() if f != "L"]
        row = saturation.round_row(s)
        self.assertEqual((row["round"], row["status"]), ("no", "invalid"))
        self.assertIn("families left out: L", row["note"])
        del s["families"]
        self.assertEqual(saturation.round_row(s)["round"], "no")
        s = summary("2026-12-27", 1, findings=["L"])
        s["families"] = [f for f in explore.families() if f != "L"]
        row = saturation.round_row(s)
        self.assertEqual((row["round"], row["status"]), ("no", "pending"))

    def test_every_family_has_a_cluster(self):
        for fam in explore.families():
            self.assertIn(saturation.cluster_of(fam), saturation.CLUSTERS)
        self.assertEqual(saturation.cluster_of(family_of("W3")), "deadlines")


if __name__ == "__main__":
    unittest.main()
