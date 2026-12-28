//! `una diff` and `una diff snapshot` (`spec/33`, ADR 0128, #1316), over copies of
//! `examples/events`, each with one change: what is reported, with which verdict, and that the
//! output is the same on every run. Tier 1 needs the solver, as `una check` does. The
//! categories that a small edit does not reach are tested over snapshots made by hand, in
//! `src/guarantee/compare_tests.rs`.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

#[path = "common/pinned_una.rs"]
mod pinned_una;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const DATE: &str = "2026-12-24";

fn repository() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn una_in(dir: &Path, args: &[&str]) -> Output {
    Command::new(pinned_una::una())
        .env("HOME", env!("CARGO_TARGET_TMPDIR"))
        .env_remove("UNA_PROOF_KEY")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

fn stdout(output: &Output) -> &str {
    std::str::from_utf8(&output.stdout).unwrap()
}

fn stderr(output: &Output) -> &str {
    std::str::from_utf8(&output.stderr).unwrap()
}

/// A new directory for the test `name`.
fn scratch(name: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("guarantee-diff-{name}"));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

/// Copies the package at `from` to `to`, without its proof cache.
fn copy_package(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        if name == ".una" {
            continue;
        }
        if entry.file_type().unwrap().is_dir() {
            copy_package(&entry.path(), &to.join(&name));
        } else {
            std::fs::copy(entry.path(), to.join(&name)).unwrap();
        }
    }
}

/// `examples/events` copied to `package` in `root`.
fn events(root: &Path) -> PathBuf {
    let package = root.join("package");
    copy_package(&repository().join("examples/events"), &package);
    package
}

/// Replaces each `from`, which `file` of `package` has, with its `to`.
fn edit(package: &Path, file: &str, edits: &[(&str, &str)]) {
    let path = package.join(file);
    let mut text = std::fs::read_to_string(&path).unwrap();
    for (from, to) in edits {
        assert!(text.contains(from), "{file} has {from:?}");
        text = text.replace(from, to);
    }
    std::fs::write(path, text).unwrap();
}

/// Writes the snapshot of `package` at `out` and returns its text.
fn snapshot(root: &Path, out: &str) -> String {
    let output = una_in(
        root,
        &["diff", "snapshot", "package", "--out", out, "--date", DATE],
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(stdout(&output).starts_with(&format!("wrote {out} (sha256 ")));
    std::fs::read_to_string(root.join(out)).unwrap()
}

/// The document of `una diff` with `args`, which must exit with 0.
fn diff(root: &Path, args: &[&str]) -> Value {
    let mut all = vec!["--json", "diff", "--date", DATE];
    all.extend(args);
    let output = una_in(root, &all);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stderr(&output), "");
    let text = stdout(&output);
    assert_eq!(text.matches('\n').count(), 1, "one line");
    assert!(text.starts_with("{\"schema\":\"una.guarantee-diff/1\""));
    serde_json::from_str(text).unwrap()
}

/// The changes of `document`: category, verdict and subject, in the report's order.
fn changes(document: &Value) -> Vec<(&str, &str, &str)> {
    document["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|change| {
            let symbol = &change["symbol"];
            (
                change["category"].as_str().unwrap(),
                change["verdict"].as_str().unwrap(),
                symbol["current"]
                    .as_str()
                    .or(symbol["baseline"].as_str())
                    .unwrap(),
            )
        })
        .collect()
}

#[test]
fn a_snapshot_is_the_same_bytes_on_every_run_and_from_every_directory() {
    let root = scratch("same-bytes");
    let package = events(&root);
    let first = snapshot(&root, "a.json");
    assert!(first.starts_with("{\"schema\":\"una.guarantee-snapshot/1\",\"tool\":"));
    assert_eq!(first.matches('\n').count(), 1);
    assert_eq!(snapshot(&root, "b.json"), first);
    // Over itself, which is a snapshot, and from inside the package, as a document.
    assert_eq!(snapshot(&root, "a.json"), first);
    let output = una_in(
        &package,
        &[
            "diff",
            "snapshot",
            "--json",
            "--out",
            "../c.json",
            "--date",
            DATE,
        ],
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), first);
    assert_eq!(std::fs::read_to_string(root.join("c.json")).unwrap(), first);
    // It holds no path of the machine.
    assert!(!first.contains(root.to_str().unwrap()));
}

#[test]
fn an_equal_package_has_no_change_and_the_parts_not_compared_are_named() {
    let root = scratch("equal");
    events(&root);
    snapshot(&root, "base.json");
    let document = diff(&root, &["package", "--baseline", "base.json"]);
    assert_eq!(document["changes"], json!([]));
    assert_eq!(document["date"], DATE);
    assert_eq!(document["baseline"]["kind"], "snapshot");
    assert_eq!(document["current"]["kind"], "package");
    // The two sides are one snapshot: the digest a reviewer matches.
    assert_eq!(
        document["baseline"]["digest"],
        document["current"]["digest"]
    );
    // Nothing undecided is unchanged: contracts are not compared, so the outcome is not `pass`.
    assert_eq!(document["outcome"], "block");
    let contracts = document["analysis"]
        .as_array()
        .unwrap()
        .iter()
        .find(|part| part["part"] == "contracts")
        .unwrap();
    assert_eq!(contracts["status"], "not_measured");
    assert_eq!(contracts["reason"], "off");
    let keys: Vec<&String> = document.as_object().unwrap().keys().collect();
    assert_eq!(keys.len(), 15, "{keys:?}");
}

/// A change of a package: its files' edits, and what the diff reports.
struct Case {
    name: &'static str,
    edits: &'static [(&'static str, &'static [(&'static str, &'static str)])],
    expected: &'static [(&'static str, &'static str, &'static str)],
}

const CASES: &[Case] = &[
    Case {
        name: "a second escape under a raised budget",
        edits: &[
            (
                "ita.una",
                &[("checked per module 1", "checked per module 2")],
            ),
            (
                "src/events/types.una",
                &[(
                    "test \"malformed input is rejected\"",
                    "--- A second way in.\npub parse_mobile(raw: Text) -> Phone\n  fails PhoneError\n=\n  checked(raw, valid_phone(it)) else fail Malformed\n\ntest \"malformed input is rejected\"",
                )],
            ),
        ],
        expected: &[
            ("escape.budget.raised", "regression", "@package"),
            (
                "escape.checked.added",
                "regression",
                "events.types.parse_mobile",
            ),
            ("symbol.public.added", "change", "events.types.parse_mobile"),
        ],
    },
    Case {
        name: "a policy that answers to another owner, in a trusted module",
        edits: &[("src/events/keys.una", &[("owner privacy", "owner sales")])],
        expected: &[
            (
                "information.policy.changed",
                "regression",
                "events.keys.attendee_key",
            ),
            (
                "trusted.module.changed",
                "regression",
                "@module.events.keys",
            ),
        ],
    },
    Case {
        name: "a requirement reworded",
        edits: &[(
            "src/events/seating.una",
            &[("is always shown as sold out", "may be shown as sold out")],
        )],
        expected: &[(
            "requirement.text.changed",
            "regression",
            "@requirement.EVENTS_3",
        )],
    },
    Case {
        name: "a requirement that no function derives from",
        edits: &[(
            "src/events/seating.una",
            &[("  derived from EVENTS_3\n", "")],
        )],
        expected: &[(
            "requirement.derivation.lost",
            "regression",
            "@requirement.EVENTS_3",
        )],
    },
    Case {
        name: "a function renamed",
        edits: &[
            ("src/events/seating.una", &[("clamp_seats", "bound_seats")]),
            ("src/events/main.una", &[("clamp_seats", "bound_seats")]),
        ],
        expected: &[("symbol.renamed", "change", "events.seating.bound_seats")],
    },
    Case {
        name: "a label category more",
        edits: &[("ita.una", &[("  Location\n", "  Location\n  Health\n")])],
        expected: &[("information.category.added", "change", "@label.Health")],
    },
    Case {
        name: "a grant more",
        edits: &[("ita.una", &[("    console\n", "    console\n    clock\n")])],
        expected: &[("authority.grant.widened", "regression", "@grant.Clock")],
    },
    Case {
        name: "a memory limit",
        edits: &[(
            "ita.una",
            &[(
                "  entry events.main\n",
                "  entry events.main\n  max_memory 512\n",
            )],
        )],
        expected: &[("toolchain.profile.changed", "regression", "@package")],
    },
    Case {
        name: "a requirement no longer in force",
        edits: &[(
            "src/events/seating.una",
            &[("  status active\n", "  status proposed\n")],
        )],
        expected: &[(
            "requirement.deactivated",
            "regression",
            "@requirement.EVENTS_3",
        )],
    },
    Case {
        name: "a function moved in its file",
        edits: &[(
            "src/events/types.una",
            &[("--- The only way", "-- A note.\n\n--- The only way")],
        )],
        expected: &[],
    },
];

#[test]
fn each_change_is_reported_with_its_verdict() {
    for (index, case) in CASES.iter().enumerate() {
        let root = scratch(&format!("case-{index}"));
        let package = events(&root);
        snapshot(&root, "base.json");
        for (file, edits) in case.edits {
            edit(&package, file, edits);
        }
        let document = diff(&root, &["package", "--baseline", "base.json"]);
        assert_eq!(changes(&document), case.expected, "{}", case.name);
        assert_eq!(document["outcome"], "block", "{}", case.name);

        // Two files give the changes that a package and a file give.
        snapshot(&root, "head.json");
        let files = diff(&root, &["--from", "base.json", "--to", "head.json"]);
        assert_eq!(files["changes"], document["changes"], "{}", case.name);
        assert_eq!(files["current"]["kind"], "snapshot");
    }
}

/// The part `name` of a document's `analysis`.
fn part<'d>(document: &'d Value, name: &str) -> &'d Value {
    let parts = document["analysis"].as_array().unwrap();
    parts.iter().find(|part| part["part"] == name).unwrap()
}

#[test]
fn a_contract_removed_is_never_read_as_no_difference() {
    let root = scratch("contract");
    let package = events(&root);
    snapshot(&root, "base.json");
    edit(
        &package,
        "src/events/seating.una",
        &[("  ensures e.remaining < 1 implies result is SoldOut\n", "")],
    );
    let document = diff(&root, &["package", "--baseline", "base.json"]);
    assert_eq!(document["changes"], json!([]));
    assert_eq!(document["outcome"], "block");
    let not_compared = document["summary"]["not_compared"].as_array().unwrap();
    assert!(not_compared.contains(&json!("contracts")));
    assert_eq!(
        part(&document, "contracts")["differs"],
        json!(["events.seating.availability"])
    );
    assert_eq!(part(&document, "project_files")["status"], "complete");
    let output = una_in(&root, &["diff", "package", "--baseline", "base.json"]);
    let first = stdout(&output).lines().next().unwrap();
    assert!(
        first.starts_with(
            "guarantee diff: block, 0 changes in the parts compared; not compared: contracts, "
        ),
        "{first}"
    );
}

#[test]
fn a_label_removed_from_a_field_is_a_regression_that_names_it() {
    let root = scratch("field-label");
    let package = events(&root);
    let with_kind = |field: &str| {
        edit(
            &package,
            "src/events/types.una",
            &[(
                "pub kind PhoneError = | Malformed\n",
                &format!(
                    "pub kind PhoneError = | Malformed\n\npub kind Contact\n  phone: {field}\n"
                ),
            )],
        );
    };
    with_kind("secret[PII] Text");
    snapshot(&root, "base.json");
    edit(
        &package,
        "src/events/types.una",
        &[("  phone: secret[PII] Text\n", "  phone: Text\n")],
    );
    let document = diff(&root, &["package", "--baseline", "base.json"]);
    assert_eq!(
        changes(&document),
        [(
            "information.label.lowered",
            "regression",
            "events.types.Contact"
        )]
    );
    let change = &document["changes"][0];
    assert_eq!(
        change["before"],
        json!({ "position": "phone", "label": "secret[PII]" })
    );
    assert_eq!(change["code"], "UQ9103");
    let information = part(&document, "information");
    assert_eq!(information["status"], "partial");
    assert_eq!(information["differs"], json!([]));
}

/// ADR 0093 rule 16: a call that grants a boundary by a provider it did not have.
#[test]
fn a_boundary_granted_by_another_handler_is_a_regression() {
    let root = scratch("boundary-grant");
    let package = root.join("package");
    copy_package(
        &repository().join("tests/conformance/security/ceiling_handler_within_ceiling"),
        &package,
    );
    let base = snapshot(&root, "base.json");
    assert!(
        base.contains(
            "\"boundary_grants\":[{\"boundary\":\"agent.triage\",\"grants\":[{\"capability\":\"Tickets\",\"provider\":\"binding\",\"handler\":null,\"operations\":[\"comment\"]}"
        ),
        "{base}"
    );
    edit(
        &package,
        "src/desk/app.una",
        &[(
            "  remark_plain(2) with @desk = queue(open)\n",
            "  remark_plain(2) with @desk = queue(open)\n  note(3, text: \"late\") with @tickets = queue(open)\n",
        )],
    );
    snapshot(&root, "head.json");
    let subject = "@boundary.agent.triage";
    let there = diff(&root, &["--from", "base.json", "--to", "head.json"]);
    assert_eq!(
        changes(&there),
        [("authority.boundary_grant.widened", "regression", subject)]
    );
    assert_eq!(part(&there, "boundary_grants")["status"], "complete");
    let back = diff(&root, &["--from", "head.json", "--to", "base.json"]);
    assert_eq!(
        changes(&back),
        [("authority.boundary_grant.narrowed", "change", subject)]
    );
}

/// ADR 0094 rule 5: an operation labeled where it was not rests on H5, and a first write of
/// a file on H2.
#[test]
fn a_new_use_of_the_host_or_of_a_label_rests_on_a_premise() {
    let root = scratch("premise");
    let package = root.join("package");
    std::fs::create_dir_all(package.join("src")).unwrap();
    std::fs::write(
        package.join("una.toml"),
        "[package]\nname = \"premises\"\nversion = \"0.1.0\"\nedition = \"0.3\"\n\n[labels]\ncategories = [\"Service\"]\n",
    )
    .unwrap();
    std::fs::copy(
        repository().join("verification.lock"),
        package.join("verification.lock"),
    )
    .unwrap();
    std::fs::write(
        package.join("src/m.una"),
        "module m

import std.host (FileError, Files)

pub capability Store
  op owner(file: Text) -> Text
  op role(file: Text) -> Text

--- The owner of a file, as the service sees it.
pub refusal(file: Text) -> internal[Service] Text
  uses @store: Store[owner gives internal[Service], role]
=
  @store.owner(file)

--- Reads a file and passes its failure on.
pub load(path: Text) -> internal Text
  uses @files: Files[read]
  fails FileError
=
  @files.read(path)
    if error pass
",
    )
    .unwrap();
    let base = snapshot(&root, "base.json");
    assert!(
        base.contains(
            "{\"id\":\"H5\",\"uses\":[{\"symbol\":\"m.refusal\",\"capability\":\"Store\",\"host\":false,\"operation\":\"owner\",\"label\":{\"level\":1,"
        ),
        "{base}"
    );
    edit(
        &package,
        "src/m.una",
        &[
            ("role]\n", "role gives internal[Service]]\n"),
            ("Files[read]", "Files[read, write]"),
        ],
    );
    let document = diff(&root, &["package", "--baseline", "base.json"]);
    assert_eq!(
        changes(&document),
        [
            (
                "authority.footprint.widened",
                "regression",
                "@footprint.Files.write"
            ),
            ("authority.label.widened", "regression", "m.refusal"),
            ("authority.uses.widened", "regression", "m.load"),
            ("trusted.premise.added", "regression", "@premise.H2"),
            ("trusted.premise.added", "regression", "@premise.H5"),
        ]
    );
    assert_eq!(part(&document, "premises")["status"], "complete");
}

#[test]
fn a_cold_and_a_warm_proof_cache_give_the_same_bytes() {
    let root = scratch("cache");
    let package = events(&root);
    snapshot(&root, "base.json");
    for json in [true, false] {
        let cache = package.join(".una");
        if cache.exists() {
            std::fs::remove_dir_all(&cache).unwrap();
        }
        let mut args = vec!["diff", "package", "--baseline", "base.json", "--date", DATE];
        if json {
            args.push("--json");
        }
        let cold = una_in(&root, &args);
        let warm = una_in(&root, &args);
        assert_eq!(cold.status.code(), Some(0), "{}", stderr(&cold));
        assert_eq!(stdout(&cold), stdout(&warm));
        assert_eq!(stderr(&cold), stderr(&warm));
    }
}

#[test]
fn an_unproven_obligation_is_said_on_stderr_in_every_mode() {
    let root = scratch("unproven");
    let package = events(&root);
    snapshot(&root, "base.json");
    // An event with no seats now shows as `Few`, which the `ensures` denies.
    edit(
        &package,
        "src/events/seating.una",
        &[("in 0..0 -> SoldOut", "in 0..0 -> Few")],
    );
    for mode in [&["--json"][..], &[]] {
        let mut args = mode.to_vec();
        args.extend(["diff", "package", "--baseline", "base.json"]);
        let output = una_in(&root, &args);
        // Without `--gate` the report is the result (`spec/33 §9` rule 4).
        assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
        assert!(
            stderr(&output).contains("not proven; exit code 0 says only that the report was made"),
            "{}",
            stderr(&output)
        );
        let mut args = mode.to_vec();
        args.extend(["diff", "snapshot", "package", "--out", "head.json"]);
        let output = una_in(&root, &args);
        assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
        assert!(
            stderr(&output).contains("not proven; the snapshot records them"),
            "{}",
            stderr(&output)
        );
    }
    let document = {
        let args = ["--json", "diff", "--from", "base.json", "--to", "head.json"];
        serde_json::from_str::<Value>(stdout(&una_in(&root, &args))).unwrap()
    };
    assert_eq!(part(&document, "check")["reason"], "check_failed");
    assert_eq!(document["outcome"], "block");
}

/// A name in `una.toml` is any text: it writes no line of the report.
#[test]
fn a_package_s_name_writes_no_line_of_the_report() {
    let root = scratch("forged");
    let package = root.join("package");
    std::fs::create_dir_all(package.join("src")).unwrap();
    std::fs::write(
        package.join("una.toml"),
        "[package]\nname = \"p 1.0.0, edition 0.3\\noutcome: pass, with no approval applied\"\nversion = \"0.1.0\"\nedition = \"0.3\"\n",
    )
    .unwrap();
    std::fs::write(
        package.join("verification.lock"),
        "encoding_version = \"una-smt-1\"\nsolver = \"z3\"\nsolver_version = \"5.1.0\"\nlogic = \"QF_UFLIA\"\nstep_budget = 5000000\nrandom_seed = 0\n",
    )
    .unwrap();
    std::fs::write(
        package.join("src/m.una"),
        "module m\n\npub f(a: Int) -> Int = a + 1\n",
    )
    .unwrap();
    snapshot(&root, "base.json");
    let output = una_in(&root, &["diff", "package", "--baseline", "base.json"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let outcomes: Vec<&str> = stdout(&output)
        .lines()
        .filter(|line| line.starts_with("outcome: "))
        .collect();
    assert_eq!(outcomes, ["outcome: block, with no approval applied"]);
}

#[test]
fn the_human_report_states_the_outcome_the_changes_and_the_limits() {
    let root = scratch("human");
    let package = events(&root);
    snapshot(&root, "base.json");
    edit(
        &package,
        "src/events/keys.una",
        &[("owner privacy", "owner sales")],
    );
    snapshot(&root, "head.json");
    let output = una_in(
        &root,
        &[
            "diff",
            "--from",
            "base.json",
            "--to",
            "head.json",
            "--date",
            DATE,
        ],
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let text = stdout(&output);
    let mut rest = text;
    // In the order of `spec/33 §10.2` rule 1.
    for part in [
        "guarantee diff: block, 2 changes in the parts compared; not compared: ",
        "package events_example 0.1.0, edition 0.5\n",
        "baseline: snapshot base.json\n",
        "current: snapshot head.json\n",
        "both sides were read from files; no package was checked\n",
        "date: 2026-12-24\n",
        "outcome: block, with no approval applied\n",
        "regression (2):\n",
        "  information.policy.changed events.keys.attendee_key\n",
        "    basis: fact; ",
        "  trusted.module.changed @module.events.keys\n",
        "obligations of the baseline: ",
        "requirements of the current: 1, 1 active, 1 with a derived function\n",
        "approvals: 0\n",
        "not complete:\n",
        "  contracts: not_measured (off): signatures, ",
        "never compared:\n",
        "outside the verification model: ",
    ] {
        let at = rest.find(part);
        assert!(at.is_some(), "{part:?}, in its place, in:\n{text}");
        rest = &rest[at.unwrap()..];
    }
}

#[test]
fn a_run_that_cannot_compare_is_a_usage_error() {
    let root = scratch("usage");
    let package = events(&root);
    let good = snapshot(&root, "base.json");
    std::fs::write(
        root.join("edited.json"),
        good.replace("\"max_memory\":null", "\"max_memory\":null,\"extra\":1"),
    )
    .unwrap();
    std::fs::write(root.join("text.json"), "not a snapshot\n").unwrap();
    for args in [
        &["diff"][..],
        &["diff", "package"],
        &["diff", "--from", "base.json"],
        &["diff", "--to", "base.json"],
        &[
            "diff",
            "package",
            "--from",
            "base.json",
            "--to",
            "base.json",
        ],
        &[
            "diff",
            "--baseline",
            "base.json",
            "--from",
            "base.json",
            "--to",
            "base.json",
        ],
        &["diff", "package", "--baseline", "missing.json"],
        &["diff", "package", "--baseline", "edited.json"],
        &["diff", "package", "--baseline", "text.json"],
        &["diff", "missing", "--baseline", "base.json"],
        &[
            "diff",
            "package",
            "--baseline",
            "base.json",
            "--date",
            "2026-02-30",
        ],
        // A gate, a log and an initial baseline come with a later slice: they are never ignored.
        &["diff", "package", "--baseline", "base.json", "--gate"],
        &["diff", "package", "--baseline", "base.json", "--sarif"],
        &[
            "diff",
            "snapshot",
            "package",
            "--out",
            "x.json",
            "--initial",
        ],
        &["diff", "snapshot", "package"],
        // A path that holds something else is not written over.
        &["diff", "snapshot", "package", "--out", "package/ita.una"],
    ] {
        let output = una_in(&root, args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert_eq!(stdout(&output), "", "{args:?}");
        assert!(stderr(&output).starts_with("error: "), "{args:?}");
    }
    assert_eq!(
        std::fs::read(package.join("ita.una")).unwrap(),
        std::fs::read(repository().join("examples/events/ita.una")).unwrap()
    );
}

#[test]
fn a_package_that_is_rejected_has_no_snapshot() {
    let root = scratch("rejected");
    let package = events(&root);
    snapshot(&root, "base.json");
    edit(
        &package,
        "src/events/seating.una",
        &[("in 0..0 -> SoldOut", "in 0..0 -> Missing")],
    );
    let output = una_in(
        &root,
        &["diff", "snapshot", "package", "--out", "head.json"],
    );
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert!(!root.join("head.json").exists());
    let output = una_in(
        &root,
        &["--json", "diff", "package", "--baseline", "base.json"],
    );
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    let document: Value = serde_json::from_str(stdout(&output)).unwrap();
    assert_eq!(document["schema"], "una.diagnostics/1");
}
