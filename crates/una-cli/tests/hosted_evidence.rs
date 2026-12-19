//! `scripts/hosted-evidence.sh` (#2106, ADR 0124 rule 31 as its amendment of 2026-11-27 reads
//! it, `docs/release-gates.md` §2 "The hosted x86-64 evidence"): the gate machine takes the
//! `linux` and `limits-linux` gates of `x86_64-unknown-linux-gnu` from the hosted runner's
//! artifact of the gated commit, and passes only on a complete, untampered artifact of that
//! commit from a native x86-64 machine. A stand-in `gh` serves the run and the artifact, so the
//! test reads nothing from GitHub.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
const OTHER: &str = "fedcba9876543210fedcba9876543210fedcba98";

/// Writes an artifact of `leg` on `commit` into `dir`, as scripts/hosted-x86-64.sh writes one,
/// with the manifest lines `extra` appended or put in place of their key, then `tamper` run in
/// `dir` after the digests are written.
fn artifact(dir: &Path, leg: &str, commit: &str, manifest: &[(&str, &str)], tamper: &str) {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
    let mut keys = vec![
        ("leg", leg.to_owned()),
        ("commit", commit.to_owned()),
        ("result", "PASS".to_owned()),
        ("image", "ubuntu24 20261117.1".to_owned()),
        (
            "kernel",
            "Linux 6.11.0-1018-azure #18~24.04.1-Ubuntu SMP x86_64".to_owned(),
        ),
        ("cpu", "AMD EPYC 7763 64-Core Processor".to_owned()),
        ("cpus", "4".to_owned()),
        ("emulation", "native".to_owned()),
        ("docker_architecture", "x86_64".to_owned()),
        (
            "run",
            "https://github.com/una-lang/una/actions/runs/7 attempt 1".to_owned(),
        ),
    ];
    for (key, value) in manifest {
        match keys.iter_mut().find(|(k, _)| k == key) {
            Some(entry) => entry.1 = (*value).to_owned(),
            None => keys.push((key, (*value).to_owned())),
        }
    }
    let lines: String = keys
        .iter()
        .filter(|(_, value)| value != "<none>")
        .map(|(key, value)| format!("{key}={value}\n"))
        .collect();
    let script = r#"
        set -e
        cd "$1"
        leg=$2 commit=$3
        sum() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$@"; else shasum -a 256 "$@"; fi; }
        printf '== the leg\nhosted x86-64: PASS (%s on %s)\n' "$leg" "$commit" > "$leg.log"
        printf '%s' "$4" > "$leg.manifest"
        if [ "$leg" = archive ]; then
            name=una-9.9.9-x86_64-unknown-linux-gnu.tar.gz
            printf 'archive' > "$name"
            sum "$name" > "$name.sha256"
            printf 'archive=%s\narchive_sha256=%s\n' "$name" "$(sum "$name" | cut -d ' ' -f 1)" >> "$leg.manifest"
            printf 'output: /work/target/release-remapped/release-toolchain/deps/una\n' > una.link-trace
        fi
        grep -q '^log_sha256=' "$leg.manifest" \
            || echo "log_sha256=$(sum "$leg.log" | cut -d ' ' -f 1)" >> "$leg.manifest"
        sum "$leg.log" "$leg.manifest" > SHA256SUMS
        [ "$leg" != archive ] || sum una.link-trace >> SHA256SUMS
        eval "$5"
    "#;
    let status = Command::new("sh")
        .arg("-c")
        .arg(script)
        .arg("sh")
        .arg(dir)
        .arg(leg)
        .arg(commit)
        .arg(lines)
        .arg(tamper)
        .status()
        .unwrap();
    assert!(status.success());
}

/// One run of the API's listing of a workflow's runs.
fn run_json(id: u64, event: &str, sha: &str, conclusion: &str, attempt: u32) -> String {
    format!(
        r#"{{"id":{id},"event":"{event}","head_sha":"{sha}","status":"completed","conclusion":"{conclusion}","run_attempt":{attempt},"html_url":"https://github.com/una-lang/una/actions/runs/{id}"}}"#
    )
}

/// The API's listing of the runs `runs`, newest first.
fn listing(runs: &[String]) -> String {
    format!(
        r#"{{"total_count":{},"workflow_runs":[{}]}}"#,
        runs.len(),
        runs.join(",")
    )
}

/// The API's listing of a run's jobs: the four legs, `leg` with `conclusion`, `group` and
/// `labels`, the others passed on a hosted runner.
fn jobs_json(leg: &str, conclusion: &str, group: &str, labels: &str) -> String {
    let jobs: Vec<String> = ["z3-library (one)", "linux", "limits-linux", "archive"]
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let (conclusion, group, labels) = if *name == leg {
                (conclusion, group, labels)
            } else {
                ("success", "GitHub Actions", r#"["ubuntu-24.04"]"#)
            };
            format!(
                r#"{{"id":{i},"name":"{name}","conclusion":"{conclusion}","runner_group_name":"{group}","labels":{labels},"runner_name":"GitHub Actions {i}"}}"#
            )
        })
        .collect();
    format!(r#"{{"total_count":4,"jobs":[{}]}}"#, jobs.join(","))
}

/// The jobs of a run whose every leg passed on a GitHub-hosted runner.
fn hosted_jobs() -> String {
    jobs_json("linux", "success", "GitHub Actions", r#"["ubuntu-24.04"]"#)
}

/// The run that the stand-in serves an artifact of.
const RUN_ID: u64 = 7;

/// The listing of one successful dispatched run of SHA, [`RUN_ID`], attempt 1.
fn one_run() -> String {
    listing(&[run_json(RUN_ID, "workflow_dispatch", SHA, "success", 1)])
}

/// Runs scripts/hosted-evidence.sh for `leg` of SHA with a stand-in `gh`, which serves
/// `runs` for the listing of the workflow's runs of SHA (and fails any other listing), `jobs`
/// for the jobs of run [`RUN_ID`], attempt 1, and `served` as the artifact of run [`RUN_ID`]
/// only: a download of any other run fails, so the run chosen shows (#2328).
fn evidence(tmp: &Path, leg: &str, runs: &str, jobs: &str, served: &Path) -> Output {
    let gh = tmp.join("gh");
    std::fs::write(tmp.join("runs.json"), runs).unwrap();
    std::fs::write(tmp.join("jobs.json"), jobs).unwrap();
    std::fs::write(
        &gh,
        format!(
            "#!/bin/sh\ncase $1:$2 in\n  api:repos/una-lang/una/actions/workflows/linux-x86-64.yml/runs\\?head_sha={SHA}\\&*) cat '{runs}' ;;\n  api:repos/una-lang/una/actions/runs/{RUN_ID}/attempts/1/jobs*) cat '{jobs}' ;;\n  run:download) [ \"$3\" = {RUN_ID} ] || {{ echo \"no artifact of run $3\" >&2; exit 1; }}\n    while [ $# -gt 0 ]; do [ \"$1\" = --dir ] && dir=$2; shift; done; cp -R '{served}'/. \"$dir\"/ ;;\n  *) echo \"unexpected: $*\" >&2; exit 9 ;;\nesac\n",
            runs = tmp.join("runs.json").display(),
            jobs = tmp.join("jobs.json").display(),
            served = served.display()
        ),
    )
    .unwrap();
    let status = Command::new("chmod").arg("755").arg(&gh).status().unwrap();
    assert!(status.success());
    Command::new(root().join("scripts/hosted-evidence.sh"))
        .arg(SHA)
        .arg(leg)
        .arg(tmp.join("out"))
        .env("UNA_HOSTED_GH", &gh)
        .output()
        .unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// A refused artifact: what it is, its commit, its manifest's changes, the tampering after
/// its digests, and what the refusal says.
type Case<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)], &'a str, &'a str);

#[test]
fn a_complete_native_artifact_of_the_gated_commit_passes_and_is_kept() {
    let tmp = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("hosted-evidence-pass");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    for leg in ["linux", "limits-linux", "archive"] {
        let served = tmp.join(format!("served-{leg}"));
        artifact(&served, leg, SHA, &[], "");
        let output = evidence(&tmp, leg, &one_run(), &hosted_jobs(), &served);
        let out = stdout(&output);
        assert_eq!(output.status.code(), Some(0), "{leg}: {out}");
        assert!(
            out.contains(&format!("hosted evidence: PASS ({leg} of {SHA}, run https://github.com/una-lang/una/actions/runs/7 attempt 1, image ubuntu24 20261117.1")),
            "{leg}: {out}"
        );
        // The runner's whole log is in the gate's output, and the files stay in OUT.
        assert!(
            out.contains(&format!("\n| hosted x86-64: PASS ({leg} on {SHA})\n")),
            "{out}"
        );
        assert!(tmp.join(format!("out/{leg}/{leg}.manifest")).is_file());
        if leg == "archive" {
            assert!(
                out.lines().any(|l| l.starts_with(
                    "hosted: archive una-9.9.9-x86_64-unknown-linux-gnu.tar.gz sha256 "
                )),
                "{out}"
            );
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

/// The timing-channel tests that failed on the runner as a warning (Owner decision 61, #2827):
/// the linux leg's manifest names them as `timing_channel_warn`, the evidence still passes and
/// prints them for the `linux` gate's confirmation, and a value that is not `PATH::TEST` words
/// fails the evidence.
#[test]
fn the_runner_s_timing_channel_warnings_need_two_of_three_on_the_runner() {
    // Owner decision 67 (#2827): a warning of the runner counts only with its x86-64
    // confirmation, the test passing both of its runs again alone (2 of 3) in the manifest.
    let tmp = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("hosted-evidence-timing");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let served = tmp.join("served");
    let interpreter = "crates/una-cli/tests/timing_channels.rs::serve_prefix_secret_interpreter";
    let native = "crates/una-cli/tests/timing_channels.rs::serve_prefix_secret_native";
    let warned = format!("{interpreter} {native}");
    let both = format!("{interpreter}=failed,passed,passed {native}=failed,passed,passed");
    let run = |warn: &str, runs: &str| {
        artifact(
            &served,
            "linux",
            SHA,
            &[("timing_channel_warn", warn), ("timing_channel_runs", runs)],
            "",
        );
        let output = evidence(&tmp, "linux", &one_run(), &hosted_jobs(), &served);
        let out = stdout(&output);
        (output.status.code(), out)
    };
    let (code, out) = run(&warned, &both);
    assert_eq!(code, Some(0), "{out}");
    assert!(
        out.lines().any(|line| line
            == format!(
                "hosted: timing-channel WARN {warned} (failed, then passed 2 runs alone on the runner: 2 of 3 on x86-64, #2827)"
            )),
        "{out}"
    );
    // None named: no such line.
    let (code, out) = run("", "");
    assert_eq!(code, Some(0), "{out}");
    assert!(!out.contains("hosted: timing-channel WARN"), "{out}");
    // A warning without its 2 of 3, or with another record of runs: the evidence fails.
    for runs in [
        String::new(),
        format!("{interpreter}=failed,passed,passed"),
        format!("{interpreter}=failed,passed,passed {native}=failed,passed,failed"),
        format!("{interpreter}=failed,passed,passed {native}=failed,failed,passed"),
        format!("{interpreter}=failed,passed,passed {native}x=failed,passed,passed"),
    ] {
        let (code, out) = run(&warned, &runs);
        assert_eq!(code, Some(1), "{runs}: {out}");
        assert!(
            out.contains("its timing_channel_runs has no "),
            "{runs}: {out}"
        );
    }
    // A value that is not PATH::TEST: the evidence fails.
    let (code, out) = run("serve_prefix_secret_native;rm", "");
    assert_eq!(code, Some(1), "{out}");
    assert!(out.contains("timing_channel_warn names"), "{out}");
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Owner decision 92 (2026-12-12): a timing-channel verdict that failed on the hosted runner
/// without 2 of 3 is recorded, not failed. The linux leg's manifest names it as
/// `timing_channel_record`, `PATH::TEST=failed,R2,R3`, the same entry as in
/// `timing_channel_runs`; the evidence passes and prints it for the nightly record, and a value
/// that is not such an entry, or that the runs do not hold, fails the evidence.
#[test]
fn the_runner_s_recorded_timing_verdicts_are_printed_and_never_fail_the_evidence() {
    let tmp = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("hosted-evidence-record");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let served = tmp.join("served");
    let test = "crates/una-cli/tests/timing_channels.rs::serve_prefix_secret_interpreter";
    let three = format!("{test}=failed,failed,failed");
    let run = |record: &str, runs: &str| {
        artifact(
            &served,
            "linux",
            SHA,
            &[
                ("timing_channel_warn", ""),
                ("timing_channel_runs", runs),
                ("timing_channel_record", record),
            ],
            "",
        );
        let output = evidence(&tmp, "linux", &one_run(), &hosted_jobs(), &served);
        (output.status.code(), stdout(&output))
    };
    let (code, out) = run(&three, &three);
    assert_eq!(code, Some(0), "{out}");
    assert!(
        out.lines().any(|line| line
            == format!(
                "hosted: timing-channel RECORD {three} (hosted runner: the quiet Mac decides, Owner decision 92)"
            )),
        "{out}"
    );
    assert!(!out.contains("hosted: timing-channel WARN"), "{out}");
    // None recorded, or a manifest of before the key: no such line.
    for record in ["", "<none>"] {
        let (code, out) = run(record, "");
        assert_eq!(code, Some(0), "{record}: {out}");
        assert!(!out.contains("hosted: timing-channel RECORD"), "{out}");
    }
    // A record that the runs do not hold, or that is not PATH::TEST=failed,R2,R3: a failure.
    for (record, runs, words) in [
        (three.as_str(), "", "its timing_channel_runs does not"),
        (
            three.as_str(),
            &*format!("{test}=failed,failed,passed"),
            "its timing_channel_runs does not",
        ),
        (
            &*format!("{test}=passed,failed,failed"),
            &*format!("{test}=passed,failed,failed"),
            "not PATH::TEST=failed,R2,R3",
        ),
        (
            "serve_prefix_secret_native;rm",
            "",
            "not PATH::TEST=failed,R2,R3",
        ),
    ] {
        let (code, out) = run(record, runs);
        assert_eq!(code, Some(1), "{record}: {out}");
        assert!(out.contains(words), "{record}: {out}");
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn any_other_commit_machine_result_or_digest_fails() {
    let tmp = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("hosted-evidence-fail");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let served = tmp.join("served");
    let cases: &[Case] = &[
        (
            "another commit",
            OTHER,
            &[],
            "",
            "the manifest is of the commit",
        ),
        (
            "a failed leg",
            SHA,
            &[("result", "FAIL")],
            "",
            "the leg's result is FAIL",
        ),
        (
            "emulated",
            SHA,
            &[("emulation", "emulated")],
            "",
            "the runner was not native",
        ),
        (
            "an arm64 engine",
            SHA,
            &[("docker_architecture", "aarch64")],
            "",
            "the Docker engine was aarch64",
        ),
        (
            "an aarch64 kernel",
            SHA,
            &[("kernel", "Linux 6.8.0 #1 SMP aarch64")],
            "",
            "the kernel was",
        ),
        (
            "another image",
            SHA,
            &[("image", "self-hosted 1")],
            "",
            "not GitHub's ubuntu-24.04",
        ),
        (
            "an image with no version",
            SHA,
            &[("image", "ubuntu24 unknown")],
            "",
            "not GitHub's ubuntu-24.04 with its version",
        ),
        (
            "another run",
            SHA,
            &[(
                "run",
                "https://github.com/una-lang/una/actions/runs/8 attempt 1",
            )],
            "",
            "the manifest is of the run",
        ),
        (
            "another attempt",
            SHA,
            &[(
                "run",
                "https://github.com/una-lang/una/actions/runs/7 attempt 2",
            )],
            "",
            "the manifest is of the run",
        ),
        (
            "a planted file whose name matches a listed one as a pattern",
            SHA,
            &[],
            "echo x > archive.lo.",
            "archive.lo. is not in SHA256SUMS",
        ),
        (
            "no image",
            SHA,
            &[("image", "<none>")],
            "",
            "not GitHub's ubuntu-24.04",
        ),
        (
            "another leg",
            SHA,
            &[("leg", "limits-linux")],
            "",
            "the manifest is of the leg",
        ),
        (
            "a changed log",
            SHA,
            &[],
            "echo more >> archive.log",
            "archive.log does not match SHA256SUMS",
        ),
        (
            "a log the manifest does not vouch for",
            SHA,
            &[("log_sha256", "0000")],
            "",
            "the log does not match its manifest",
        ),
        (
            "an unlisted file",
            SHA,
            &[],
            "echo x > planted",
            "planted is not in SHA256SUMS",
        ),
        (
            "a changed archive",
            SHA,
            &[],
            "echo x >> una-9.9.9-x86_64-unknown-linux-gnu.tar.gz",
            "does not match its manifest",
        ),
        (
            "no archive",
            SHA,
            &[],
            "rm una-9.9.9-x86_64-unknown-linux-gnu.tar.gz",
            "lacks una-9.9.9",
        ),
        (
            "no link trace",
            SHA,
            &[],
            "rm una.link-trace && grep -v una.link-trace SHA256SUMS > s && mv s SHA256SUMS",
            "holds no una.link-trace that SHA256SUMS lists",
        ),
        (
            "no sums",
            SHA,
            &[],
            "rm SHA256SUMS",
            "the artifact has no SHA256SUMS",
        ),
    ];
    for (case, commit, manifest, tamper, why) in cases {
        // The archive leg, which also carries the archive's checks. A log of another commit's
        // leg would end with that commit; the check of the manifest comes first.
        artifact(&served, "archive", commit, manifest, tamper);
        let output = evidence(&tmp, "archive", &one_run(), &hosted_jobs(), &served);
        let out = stdout(&output);
        assert_eq!(output.status.code(), Some(1), "{case}: {out}");
        assert!(
            out.contains("hosted evidence: FAIL (archive of"),
            "{case}: {out}"
        );
        assert!(out.contains(why), "{case}: {out}");
    }
    // No successful run on the commit: nothing to download, FAIL with how to make one.
    artifact(&served, "linux", SHA, &[], "");
    let output = evidence(&tmp, "linux", &listing(&[]), &hosted_jobs(), &served);
    assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
    assert!(
        stdout(&output).contains("no successful dispatched run of linux-x86-64.yml on this commit")
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn a_usage_error_is_refused() {
    for args in [
        &["abc", "linux", "out"][..],
        &[SHA, "z3-library", "out"][..],
        &[SHA, "linux"][..],
    ] {
        let output = Command::new(root().join("scripts/hosted-evidence.sh"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{args:?}");
    }
}

#[test]
fn the_gates_take_the_x86_64_legs_from_the_hosted_evidence_off_an_x86_64_engine() {
    // scripts/release-gates.sh, scripts/local-release.sh and the toolchain-free gate read the
    // hosted evidence where the Docker engine is not x86-64, and never fall back to the
    // emulated leg (#2106).
    let gates = std::fs::read_to_string(root().join("scripts/release-gates.sh")).unwrap();
    assert!(
        gates.contains("gate_linux() { hosted_or_local linux linux scripts/local-ci.sh --linux; }")
    );
    assert!(gates.contains(
        "gate_limits-linux() { hosted_or_local limits-linux limits-linux scripts/local-ci.sh --linux --limits; }"
    ));
    assert!(
        gates.contains("reader=(scripts/hosted-evidence.sh \"$SHA\" \"$leg\" \"$OUT/hosted\")")
    );
    assert!(gates.contains("RUN_READS_EVIDENCE=1 run \"$gate\" \"${reader[@]}\""));
    // The linux leg's reader is the same checker, behind the quiet Mac's confirmation of the
    // runner's timing-channel warnings (#2827).
    assert!(gates.contains("    output=$(scripts/hosted-evidence.sh \"$sha\" linux \"$dir\")"));
    assert!(gates.contains("not the archive the hosted runner checked"));
    let release = std::fs::read_to_string(root().join("scripts/local-release.sh")).unwrap();
    assert!(
        release
            .contains("\"$root/scripts/hosted-evidence.sh\" \"$commit\" archive \"$hosted_dir\"")
    );
    // The evidence outlives the run: the gates keep it under OUT/hosted, and print it whole
    // (#2327).
    assert!(release.contains("hosted_dir=${UNA_HOSTED_DIR:-"));
    assert!(release.contains("printf '%s\\n' \"$evidence\"\n"));
    assert!(gates.contains("UNA_HOSTED_DIR='$OUT/hosted/release' scripts/local-release.sh"));
    assert!(
        gates.contains("UNA_HOSTED_DIR='\"'$OUT/hosted/reproducible'\"' scripts/local-release.sh")
    );
    assert!(gates.contains("\"$SHA\" \"$OUT/hosted/toolchain-free\" $TARGETS"));
    assert!(!gates.contains("sed -n \"/^hosted: /p; /^hosted evidence: /p\""));
    assert!(release.contains("not the archive the hosted runner checked natively"));
    // The workflow runs every tracking leg, on the exact head commit, with pinned actions and no
    // secret. Its `archive` leg is removed (ADR 0124's amendment of 2026-12-17, #3263): Linux is
    // not a shipped target, and the workflow is tracking only.
    let workflow =
        std::fs::read_to_string(root().join(".github/workflows/linux-x86-64.yml")).unwrap();
    for needed in [
        "runs-on: ubuntu-24.04",
        "- leg: z3-library",
        "- leg: linux",
        "- leg: limits-linux",
        "ref: ${{ github.event.pull_request.head.sha || github.sha }}",
        "permissions:\n  contents: read",
        "scripts/hosted-x86-64.sh \"$LEG\"",
        "# Tracking only (ADR 0124's amendment of 2026-12-17, #3263)",
    ] {
        assert!(workflow.contains(needed), "the workflow lacks {needed}");
    }
    assert!(
        !workflow.contains("- leg: archive"),
        "the workflow packs no Linux archive"
    );
    assert!(
        !workflow.contains("secrets."),
        "the workflow uses no secret"
    );
    // #2427, #2419: a checkout that its group or all users can write ends una's search for an
    // enclosing manifest at once, so every loose case would read as edition 0.1; only its owner
    // writes the checkout, and its group only `target` and `.git`. The workflow's mode changes
    // are exactly these three lines, in this order (reviews 1 and 2 of #2446, L2 and L4): any
    // other `chmod`, a combined line, or an ACL, umask or `-m` mode anywhere fails here.
    let chmods: Vec<&str> = workflow
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#') && l.contains("chmod"))
        .collect();
    assert_eq!(
        chmods,
        [
            "sudo chmod -R go-w \"$GITHUB_WORKSPACE\"",
            "sudo chmod -R g+rwX \"$GITHUB_WORKSPACE/target\" \"$GITHUB_WORKSPACE/.git\"",
            "sudo chmod 755 \"$GITHUB_WORKSPACE\"",
        ],
        "the workflow changes modes beyond the checkout's three pinned lines"
    );
    // #2430: whatever the workflow's lines say, the script itself refuses, before any leg and
    // again after it, a checkout with an entry or a directory above it that others can write;
    // the guard is pinned by `the_hosted_legs_refuse_a_checkout_or_ancestor_writable_by_others`.
    // The calls are pinned in place (review 1 of #2443, L2): the one before the leg sets
    // `machine_fail` ahead of the test that keeps every leg from running, the one after sits
    // between the leg's run and the verdict, and there is no other.
    let hosted = std::fs::read_to_string(root().join("scripts/hosted-x86-64.sh")).unwrap();
    let at = |text: &str| {
        hosted
            .find(text)
            .unwrap_or_else(|| panic!("the script lacks {text}"))
    };
    let before =
        at("if [ -z \"$machine_fail\" ] && ! found=$(writable_by_others \"$root\"); then\n");
    let gate = at("\nif [ -n \"$machine_fail\" ]; then\n");
    let run = at("{ \"$step\" 2>&1; echo \"$?\" > \"$out/status\"; } | tee -a \"$log\"\n");
    let after = at("    if ! found=$(writable_by_others \"$root\"); then\n");
    let verdict = at("    say \"hosted x86-64: $result ($leg on $commit)\"\n");
    assert!(
        before < gate && gate < run && run < after && after < verdict,
        "the guard runs before every leg and after it, ahead of the verdict"
    );
    assert_eq!(
        hosted.matches("$(writable_by_others ").count(),
        3,
        "the guard is called on the checkout before and after the leg, and in its own mode"
    );
    assert!(
        hosted[after..verdict].contains("        result=FAIL\n"),
        "a hit after the leg fails it"
    );
    for line in workflow
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#'))
    {
        for word in [
            "setfacl",
            "umask",
            "chacl",
            "install -m",
            "mkdir -m",
            " --mode",
        ] {
            assert!(
                !line.contains(word),
                "the workflow sets permissions outside the pinned lines: {line}"
            );
        }
        assert!(
            !line.split_whitespace().any(|w| w == "-m"),
            "the workflow sets a mode with -m: {line}"
        );
    }
    for line in workflow
        .lines()
        .filter(|l| l.trim_start().starts_with("uses:"))
    {
        let pin = line.split('@').nth(1).unwrap_or("");
        let sha = pin.split_whitespace().next().unwrap_or("");
        assert!(
            sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()),
            "an action pinned by its full commit hash: {line}"
        );
    }
}

#[test]
fn only_the_newest_successful_dispatched_run_of_the_commit_counts() {
    // #2328: the listing holds, newer than the one good run (7), a failed dispatched run of
    // SHA (8), a successful dispatched run of another commit (9), an unfinished dispatched run
    // of SHA (10) and a successful pull request run of SHA (11). The stand-in serves an artifact
    // of run 7 only, so a filter removed from the script makes it choose another run and fail.
    let tmp = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("hosted-evidence-runs");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let served = tmp.join("served");
    artifact(&served, "linux", SHA, &[], "");
    let unfinished = run_json(10, "workflow_dispatch", SHA, "success", 1)
        .replace(r#""status":"completed""#, r#""status":"in_progress""#);
    let runs = listing(&[
        run_json(11, "pull_request", SHA, "success", 1),
        unfinished,
        run_json(9, "workflow_dispatch", OTHER, "success", 1),
        run_json(8, "workflow_dispatch", SHA, "failure", 1),
        run_json(RUN_ID, "workflow_dispatch", SHA, "success", 1),
        run_json(6, "workflow_dispatch", SHA, "success", 1),
    ]);
    let output = evidence(&tmp, "linux", &runs, &hosted_jobs(), &served);
    let out = stdout(&output);
    assert_eq!(output.status.code(), Some(0), "{out}");
    assert!(
        out.contains(
            "hosted: run https://github.com/una-lang/una/actions/runs/7 (id 7, attempt 1)"
        ),
        "{out}"
    );
    // Without run 7, none counts: the newer ones are refused, and the older 6 is chosen, whose
    // artifact the stand-in does not serve.
    let runs = listing(&[
        run_json(11, "pull_request", SHA, "success", 1),
        run_json(9, "workflow_dispatch", OTHER, "success", 1),
        run_json(8, "workflow_dispatch", SHA, "failure", 1),
    ]);
    let output = evidence(&tmp, "linux", &runs, &hosted_jobs(), &served);
    let out = stdout(&output);
    assert_eq!(output.status.code(), Some(1), "{out}");
    assert!(
        out.contains("no successful dispatched run of linux-x86-64.yml on this commit"),
        "{out}"
    );
    // A listing that is not the API's JSON fails closed.
    let output = evidence(&tmp, "linux", "not json", &hosted_jobs(), &served);
    assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
    assert!(stdout(&output).contains("is not the API's JSON"));
}

#[test]
fn the_leg_must_have_passed_on_a_github_hosted_runner() {
    // #2331: the jobs API names the runner group and the labels of the job of the leg.
    let tmp = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("hosted-evidence-jobs");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let served = tmp.join("served");
    artifact(&served, "linux", SHA, &[], "");
    for (case, jobs, why) in [
        (
            "self-hosted",
            jobs_json(
                "linux",
                "success",
                "Default",
                r#"["self-hosted","ubuntu-24.04"]"#,
            ),
            "did not pass on a GitHub-hosted ubuntu-24.04 runner",
        ),
        (
            "a runner not named as GitHub's hosted ones",
            jobs_json("linux", "success", "GitHub Actions", r#"["ubuntu-24.04"]"#).replace(
                r#""runner_name":"GitHub Actions 1""#,
                r#""runner_name":"build-box-1""#,
            ),
            "did not pass on a GitHub-hosted ubuntu-24.04 runner",
        ),
        (
            "another image",
            jobs_json("linux", "success", "GitHub Actions", r#"["ubuntu-22.04"]"#),
            "did not pass on a GitHub-hosted ubuntu-24.04 runner",
        ),
        (
            "a failed job",
            jobs_json("linux", "failure", "GitHub Actions", r#"["ubuntu-24.04"]"#),
            "did not pass on a GitHub-hosted ubuntu-24.04 runner",
        ),
        (
            "no job of the leg",
            jobs_json("other", "success", "GitHub Actions", r#"["ubuntu-24.04"]"#)
                .replace(r#""name":"linux""#, r#""name":"linux (old)""#),
            "has not exactly one job named linux",
        ),
    ] {
        let output = evidence(&tmp, "linux", &one_run(), &jobs, &served);
        let out = stdout(&output);
        assert_eq!(output.status.code(), Some(1), "{case}: {out}");
        assert!(out.contains(why), "{case}: {out}");
    }
}

#[test]
fn no_line_of_the_runners_log_reads_as_the_checkers_own() {
    // #2329: a runner log that holds a line shaped as the checker's archive line is printed
    // after `| `, so the gates, which match the checker's lines from their start, never read it.
    let tmp = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("hosted-evidence-lines");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let served = tmp.join("served");
    let planted = "hosted: archive una-9.9.9-x86_64-unknown-linux-gnu.tar.gz sha256 0000000000000000000000000000000000000000000000000000000000000000";
    artifact(
        &served,
        "archive",
        SHA,
        &[],
        &format!(
            "printf '%s\\n' '{planted}' >> archive.log && sum() {{ if command -v sha256sum >/dev/null 2>&1; then sha256sum \"$@\"; else shasum -a 256 \"$@\"; fi; }} && sed -i.bak \"s/^log_sha256=.*/log_sha256=$(sum archive.log | cut -d ' ' -f 1)/\" archive.manifest && rm archive.manifest.bak && sum archive.log archive.manifest una.link-trace > SHA256SUMS"
        ),
    );
    let output = evidence(&tmp, "archive", &one_run(), &hosted_jobs(), &served);
    let out = stdout(&output);
    assert_eq!(output.status.code(), Some(0), "{out}");
    assert!(out.contains(&format!("\n| {planted}\n")), "{out}");
    assert!(!out.lines().any(|line| line == planted), "{out}");
    assert_eq!(
        out.lines()
            .filter(|line| line.starts_with("hosted: archive "))
            .count(),
        1,
        "{out}"
    );
}

/// The guard of scripts/hosted-x86-64.sh (#2430): an entry of the checkout, or a directory above
/// it, that its group or all users can write (mode `0o022`), sticky or not, fails it, since
/// una's search for the manifest above a loose file stops there (spec/30 §1 rule 4, #2410,
/// #2419, #2427); a symbolic link's own mode does not count. The group bit, never the world
/// bit, is allowed on `target` and `.git` at the top of the checkout and below them only, as
/// the workflow leaves them. The trees are made with explicit modes, whatever the umask.
#[cfg(unix)]
#[test]
fn the_hosted_legs_refuse_a_checkout_or_ancestor_writable_by_others() {
    use std::os::unix::fs::PermissionsExt;
    let base = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("hosted-writable-by-others");
    if base.exists() {
        let _ = Command::new("chmod")
            .args(["-R", "u+rwx"])
            .arg(&base)
            .status();
        let _ = std::fs::remove_dir_all(&base);
    }
    std::fs::create_dir_all(&base).unwrap();
    let base = std::fs::canonicalize(&base).unwrap();
    let mode = |path: &Path, mode: u32| {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    let guard = |dir: &Path| {
        Command::new(root().join("scripts/hosted-x86-64.sh"))
            .arg("--writable-by-others")
            .arg(dir)
            .output()
            .unwrap()
    };
    // A checkout of directories 755 and files 644, with a link inside, a `target` and a `.git`
    // at its top, and a `target` deeper down, which is not exempt.
    let checkout = |name: &str| {
        let tree = base.join(name);
        std::fs::create_dir_all(tree.join("examples/health")).unwrap();
        std::fs::create_dir_all(tree.join("examples/target")).unwrap();
        std::fs::create_dir_all(tree.join("target/debug")).unwrap();
        std::fs::create_dir_all(tree.join(".git/objects")).unwrap();
        std::fs::write(tree.join("examples/health/ita.una"), "edition 0.4\n").unwrap();
        std::fs::write(tree.join("target/debug/una"), "").unwrap();
        std::fs::write(tree.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        std::os::unix::fs::symlink("health", tree.join("examples/link")).unwrap();
        for dir in [
            &base,
            &tree,
            &tree.join("examples"),
            &tree.join("examples/health"),
            &tree.join("examples/target"),
            &tree.join("target"),
            &tree.join("target/debug"),
            &tree.join(".git"),
            &tree.join(".git/objects"),
        ] {
            mode(dir, 0o755);
        }
        for file in ["examples/health/ita.una", "target/debug/una", ".git/HEAD"] {
            mode(&tree.join(file), 0o644);
        }
        tree
    };
    // The directories above the trees, as the una search reads them: the clean cases pass only
    // where none of them is writable by others.
    let above_clean = base
        .ancestors()
        .all(|dir| std::fs::metadata(dir).unwrap().permissions().mode() & 0o022 == 0);
    let clean_code = Some(if above_clean { 0 } else { 1 });

    // Whatever the ancestors are, no line may name a path of a tree that should pass (review 1
    // of #2443, L1).
    let names_none_in = |tree: &Path, out: &str| {
        let tree = tree.display().to_string();
        !out.lines().any(|line| {
            line.strip_prefix("writable-by-others: ")
                .is_some_and(|path| path == tree || path.starts_with(&format!("{tree}/")))
        })
    };

    let clean = checkout("clean");
    // Links that stay inside the tree, to an entry beside them and from `target` within itself.
    std::os::unix::fs::symlink("debug/una", clean.join("target/una")).unwrap();
    std::os::unix::fs::symlink("../health", clean.join("examples/target/up")).unwrap();
    let output = guard(&clean);
    let out = stdout(&output);
    assert_eq!(output.status.code(), clean_code, "{out}");
    assert!(names_none_in(&clean, &out), "clean: {out}");

    // The workflow's own modes: `target` and `.git` at the top, and what is below them, writable
    // by the group (g+rwX), pass.
    let exempt = checkout("exempt");
    for (entry, bits) in [
        ("target", 0o775),
        ("target/debug", 0o775),
        ("target/debug/una", 0o664),
        (".git", 0o775),
        (".git/objects", 0o2775),
        (".git/HEAD", 0o664),
    ] {
        mode(&exempt.join(entry), bits);
    }
    let output = guard(&exempt);
    let out = stdout(&output);
    assert_eq!(output.status.code(), clean_code, "{out}");
    assert!(names_none_in(&exempt, &out), "exempt: {out}");

    // Each entry writable by others fails, named by its path: g+w alone (775, 664, setgid 2775),
    // o+w alone, 777, sticky 1777, a file, the top, a `target` that is not the top one, and the
    // world bit under the exempt `target` and `.git`.
    let cases = [
        ("group", "examples", 0o775),
        ("group-file", "examples/health/ita.una", 0o664),
        ("setgid", "examples/health", 0o2775),
        ("other-write", "examples", 0o757),
        ("all", "examples/health", 0o777),
        ("sticky", "examples/health", 0o1777),
        ("file", "examples/health/ita.una", 0o666),
        ("top", "", 0o775),
        ("top-all", "", 0o777),
        ("deep-target", "examples/target", 0o775),
        ("target-world", "target/debug", 0o777),
        ("git-world", ".git/HEAD", 0o666),
        ("target-top-world", "target", 0o757),
    ];
    for (name, entry, bits) in cases {
        let tree = checkout(name);
        let path = tree.join(entry);
        mode(&path, bits);
        let output = guard(&tree);
        let out = stdout(&output);
        assert_eq!(output.status.code(), Some(1), "{name}: {out}");
        let path = path.display().to_string();
        let path = path.trim_end_matches('/');
        assert!(
            out.lines()
                .any(|line| line == format!("writable-by-others: {path}")),
            "{name}: {out}"
        );
    }

    // A directory above the checkout writable by others fails it too: by its group, sticky or
    // not, or by all; `target` and `.git` are exempt only at the top of the tree checked.
    for bits in [0o775, 0o777, 0o1777, 0o2775] {
        let tree = checkout("ancestor");
        mode(&tree.join("examples"), bits);
        let output = guard(&tree.join("examples/health"));
        let out = stdout(&output);
        assert_eq!(output.status.code(), Some(1), "{bits:o}: {out}");
        assert!(
            out.lines()
                .any(|line| line
                    == format!("writable-by-others: {}", tree.join("examples").display())),
            "{bits:o}: {out}"
        );
        mode(&tree.join("examples"), 0o755);
        std::fs::remove_dir_all(&tree).unwrap();
    }

    // A symbolic link whose real path leaves the checkout is refused, wherever it points, since
    // una canonicalizes a loose file before its search (review 1 of #2443, M1); so is one that
    // names nothing, and one from outside the exempt paths into them.
    let outside = base.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    mode(&outside, 0o775);
    let links: [(&str, &str, PathBuf, &str); 5] = [
        (
            "link-out",
            "examples/ext",
            outside.clone(),
            "outside the checkout",
        ),
        (
            "link-target-out",
            "target",
            outside.clone(),
            "outside the checkout",
        ),
        (
            "link-into-target",
            "examples/built",
            PathBuf::from("../target/debug"),
            "under the exempt target or .git",
        ),
        (
            "link-dangling",
            "examples/gone",
            PathBuf::from("nothing"),
            "a symbolic link that cannot be resolved",
        ),
        (
            "link-git-out",
            ".git/hooks",
            outside.clone(),
            "outside the checkout",
        ),
    ];
    for (name, entry, to, says) in links {
        let tree = checkout(name);
        let path = tree.join(entry);
        if entry == "target" {
            let _ = Command::new("chmod")
                .args(["-R", "u+rwx"])
                .arg(&path)
                .status();
            std::fs::remove_dir_all(&path).unwrap();
        }
        std::os::unix::fs::symlink(&to, &path).unwrap();
        let output = guard(&tree);
        let out = stdout(&output);
        assert_eq!(output.status.code(), Some(1), "{name}: {out}");
        let named = format!("writable-by-others: {} (", path.display());
        assert!(
            out.lines()
                .any(|line| line.starts_with(&named) && line.contains(says)),
            "{name}: {out}"
        );
    }

    // A name with a newline cannot be named by a line of output, in the tree or as the directory
    // checked, and fails (review 1 of #2443, L5): a directory `nl\n` beside a clean `nl` is not
    // judged as `nl`.
    let odd = checkout("newline-entry");
    std::fs::create_dir(odd.join("examples/a\nb")).unwrap();
    mode(&odd.join("examples/a\nb"), 0o755);
    let output = guard(&odd);
    let out = stdout(&output);
    assert_eq!(output.status.code(), Some(1), "{out}");
    assert!(out.contains("an entry's name holds a newline"), "{out}");
    let plain = checkout("nl");
    let trailing = base.join("nl\n");
    std::fs::create_dir(&trailing).unwrap();
    mode(&trailing, 0o777);
    assert_eq!(guard(&plain).status.code(), clean_code);
    let output = guard(&trailing);
    let out = stdout(&output);
    assert_eq!(output.status.code(), Some(1), "{out}");
    assert!(out.contains("holds a newline"), "{out}");

    // A tree that `find` cannot read whole proves nothing and fails.
    let unreadable = checkout("unreadable");
    mode(&unreadable.join("examples"), 0o000);
    let readable_anyway = std::fs::read_dir(unreadable.join("examples")).is_ok();
    let output = guard(&unreadable);
    if !readable_anyway {
        let out = stdout(&output);
        assert_eq!(output.status.code(), Some(1), "{out}");
        assert!(
            out.contains("find cannot read the whole tree"),
            "unreadable: {out}"
        );
    }
    mode(&unreadable.join("examples"), 0o755);

    // What is not a directory proves nothing and fails.
    let output = guard(&base.join("absent"));
    assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
    let _ = Command::new("chmod")
        .args(["-R", "u+rwx"])
        .arg(&base)
        .status();
    std::fs::remove_dir_all(&base).unwrap();
}

/// #2685: every push to main dispatches the workflow on main, so that the dispatched run of the
/// head of main, the only kind of run the checker takes (above), exists before any gate run. The
/// push's own run runs no leg; its one job may write actions and nothing else beyond reading
/// contents, runs no code of the repository, and dispatches only while main is the pushed
/// commit. A dispatched run is never cancelled; the pushes cancel each other's dispatch job.
#[test]
fn a_push_to_main_dispatches_the_legs_and_no_dispatched_run_is_cancelled() {
    let workflow =
        std::fs::read_to_string(root().join(".github/workflows/linux-x86-64.yml")).unwrap();
    for needed in [
        "on:\n  workflow_dispatch:\n",
        "  push:\n    branches:\n      - main\n",
        "  pull_request:\n    paths:\n",
        "cancel-in-progress: ${{ github.event_name != 'workflow_dispatch' }}\n",
        "group: linux-x86-64-${{ github.event_name }}-${{ github.event_name == 'push' && github.ref || github.event.pull_request.head.sha || github.sha }}\n",
        "  dispatch:\n",
        "    if: github.event_name == 'push'\n",
        "    permissions:\n      actions: write\n      contents: read\n",
        "if [ \"$head\" != \"$PUSHED\" ]; then",
        "gh api -X POST \"repos/$REPO/actions/workflows/linux-x86-64.yml/dispatches\" -f ref=main\n",
        "  leg:\n    if: github.event_name != 'push'\n",
    ] {
        assert!(workflow.contains(needed), "the workflow lacks {needed:?}");
    }
    assert!(!workflow.contains("cancel-in-progress: true"));
    // The top-level token stays read-only; only the dispatch job widens its own.
    assert!(workflow.contains("\npermissions:\n  contents: read\n"));
    assert_eq!(workflow.matches("actions: write").count(), 1);
    // The dispatch job checks out nothing: the one checkout is the legs'.
    assert_eq!(workflow.matches("uses: actions/checkout@").count(), 1);
    let dispatch =
        &workflow[workflow.find("  dispatch:\n").unwrap()..workflow.find("  leg:\n").unwrap()];
    assert!(!dispatch.contains("uses:"), "{dispatch}");
    // The checker still takes a dispatched run only (ADR 0124 rule 31 as amended 2026-11-27).
    let checker = std::fs::read_to_string(root().join("scripts/hosted-evidence.sh")).unwrap();
    assert!(checker.contains("if r.get(\"event\") == \"workflow_dispatch\"\n"));
}

/// #3245: no workflow restores or saves an Actions cache, whose archive is extracted before any
/// step can check it, and the hosted validation tests only a commit that main holds. Its first
/// step, before any checkout, checks the commit's form and that it is an ancestor of main's
/// fetched history; the dispatch input reaches the shell through the environment only; every
/// other job needs that check; and the test jobs check the test archive's digest before nextest
/// extracts it.
#[test]
fn the_hosted_validation_uses_no_cache_and_tests_only_commits_on_main() {
    let dir = root().join(".github/workflows");
    let mut names: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "yml" || x == "yaml"))
        .collect();
    names.sort();
    assert!(!names.is_empty());
    for path in &names {
        let text = std::fs::read_to_string(path).unwrap();
        assert!(
            !text.contains("actions/cache"),
            "{} uses an Actions cache",
            path.display()
        );
    }
    let workflow = std::fs::read_to_string(dir.join("validate.yml")).unwrap();
    // The check is the first step of the first job, before any checkout.
    let jobs = workflow.find("\njobs:\n").unwrap();
    let target = workflow.find("\n  target:\n").unwrap();
    assert!(target > jobs);
    let first_step = workflow[target..]
        .find("    steps:\n      - name: ")
        .unwrap()
        + target;
    let second_step = workflow[first_step + 20..]
        .find("\n      - name: ")
        .unwrap()
        + first_step
        + 20;
    let first_checkout = workflow.find("uses: actions/checkout@").unwrap();
    assert!(second_step < first_checkout, "a step runs before the check");
    let check = &workflow[first_step..second_step];
    for needed in [
        "INPUT_SHA: ${{ inputs.sha }}\n",
        "workflow_dispatch:*) sha=$INPUT_SHA ;;\n",
        "grep -Eqx '[0-9a-f]{40}'",
        "fetch --quiet --no-tags \"$REPO_URL\" '+refs/heads/main:refs/remotes/origin/main'",
        "cat-file -e \"$sha^{commit}\"",
        "merge-base --is-ancestor \"$sha\" origin/main; then",
        "echo \"sha=$sha\" >> \"$GITHUB_OUTPUT\"",
    ] {
        assert!(check.contains(needed), "the first step lacks {needed:?}");
    }
    assert!(!check.contains("uses:"), "{check}");
    // The input is never an expression inside a script: only the environment line and the
    // concurrency group name it.
    for line in workflow.lines().filter(|l| l.contains("inputs.sha")) {
        let line = line.trim();
        assert!(
            line == "INPUT_SHA: ${{ inputs.sha }}" || line.starts_with("group: validate-"),
            "inputs.sha outside the environment: {line}"
        );
    }
    // Every other job needs the job `target`.
    let body = &workflow[jobs + "\njobs:\n".len()..];
    let mut starts: Vec<(usize, &str)> = Vec::new();
    let mut offset = 0;
    for line in body.split_inclusive('\n') {
        let bare = line.trim_end();
        if bare.len() > 3
            && bare.starts_with("  ")
            && !bare.starts_with("   ")
            && bare.ends_with(':')
        {
            starts.push((offset, &bare[2..bare.len() - 1]));
        }
        offset += line.len();
    }
    assert!(starts.len() >= 6, "{starts:?}");
    for (i, (start, name)) in starts.iter().enumerate() {
        let end = starts.get(i + 1).map_or(body.len(), |s| s.0);
        let job = &body[*start..end];
        if *name == "target" {
            assert!(!job.contains("    needs:"), "{job}");
        } else {
            assert!(
                job.contains("    needs: target\n") || job.contains("    needs: [target,"),
                "the job {name} does not need the check of the commit"
            );
        }
    }
    // The archive of the tests is checked by its digest before nextest extracts it.
    let archive_check = workflow
        .find("- name: The archive of the tests, checked by its SHA-256\n")
        .unwrap();
    let extract = workflow
        .find("cargo nextest run --archive-file \"$RUNNER_TEMP/archive/tests.tar.zst\"")
        .unwrap();
    assert!(archive_check < extract);
    assert!(workflow.contains("[ \"$got\" = \"$want\" ] || { echo \"error: the archive's digest is $got, the build recorded $want\" >&2; exit 1; }"));
}

/// #2692: the class F legs of `.github/workflows/class-f.yml` are read by
/// `scripts/hosted-evidence.sh` each on its own machine, and `scripts/hosted-compare.sh` sets the
/// gate machine's results beside them; `scripts/hosted-class-f-test.sh` holds both with a
/// stand-in `gh`.
#[test]
fn the_class_f_legs_are_read_on_their_own_machines_and_compared() {
    let output = Command::new(root().join("scripts/hosted-class-f-test.sh"))
        .output()
        .unwrap();
    let out = stdout(&output);
    assert!(
        output.status.success() && out.contains("hosted class F self-test: PASS"),
        "{out}{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// #2692: the class F workflow runs every leg of `scripts/hosted-class-f.sh` on its runner, with
/// actions pinned by their full commit hash and no secret; only `dispatch` may write actions, and
/// only the job named `attest` may ask for an OIDC token or write an attestation; the tracking
/// workflow `linux-x86-64.yml` pins its actions too, and attests nothing (#3263).
#[test]
fn the_class_f_workflow_pins_its_actions_and_scopes_its_token() {
    let workflow = std::fs::read_to_string(root().join(".github/workflows/class-f.yml")).unwrap();
    let script = std::fs::read_to_string(root().join("scripts/hosted-class-f.sh")).unwrap();
    for (leg, runner) in [
        ("determinism", "ubuntu-24.04"),
        ("docs", "ubuntu-24.04"),
        ("formal", "ubuntu-24.04"),
        ("owner-replay", "ubuntu-24.04"),
    ] {
        assert!(
            workflow.contains(&format!("- leg: {leg}\n            runner: {runner}\n")),
            "the workflow lacks the leg {leg} on {runner}"
        );
        assert!(
            script.contains(&format!(" {leg} ")),
            "the script lacks {leg}"
        );
    }
    // The Linux arm64 legs stop until a Linux arm64 target returns (ADR 0124's amendment of
    // 2026-12-17, #3263).
    let legs = script
        .lines()
        .find(|line| line.starts_with("LEGS=\""))
        .expect("the LEGS line of scripts/hosted-class-f.sh");
    for leg in ["limits-linux-arm64", "archive-linux-arm64"] {
        assert!(
            !workflow.contains(&format!("- leg: {leg}\n")),
            "the workflow runs {leg}"
        );
        assert!(!legs.contains(leg), "the script runs {leg}: {legs}");
    }
    assert!(!workflow.contains("ubuntu-24.04-arm"));
    assert!(workflow.contains("runs-on: macos-26\n"));
    assert!(workflow.contains("leg: [hunt, archive-macos]\n"));
    assert!(workflow.contains("scripts/hosted-class-f.sh \"$LEG\" \"$RUNNER_TEMP/evidence\""));
    assert!(workflow.contains("name: class-f-${{ matrix.leg }}-${{ github.sha }}\n"));
    assert!(workflow.contains("\npermissions:\n  contents: read\n"));
    assert!(
        !workflow.contains("secrets."),
        "the workflow uses no secret"
    );
    assert!(script.contains("--budget record"));
    // The evidence is a dispatched run's; a push runs only the dispatch, and only on main.
    assert!(workflow.contains("  push:\n    branches:\n      - main\n\n"));
    assert!(
        !workflow.contains("- dev/") && !workflow.contains("refs/heads/dev/"),
        "the workflow runs on no development branch"
    );
    let tracking =
        std::fs::read_to_string(root().join(".github/workflows/linux-x86-64.yml")).unwrap();
    // The tracking workflow builds no archive, so it attests none (#3263).
    assert!(!tracking.contains("id-token: write") && !tracking.contains("attestations: write"));
    for line in tracking
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("uses: "))
    {
        let at = line.find('@').unwrap();
        let hash: String = line[at + 1..]
            .chars()
            .take_while(|c| !c.is_whitespace())
            .collect();
        assert!(
            hash.len() == 40 && hash.chars().all(|c| c.is_ascii_hexdigit()),
            "linux-x86-64.yml: {line} is not pinned by a full commit hash"
        );
    }
    for (name, text) in [("class-f.yml", workflow.as_str())] {
        for line in text
            .lines()
            .map(str::trim)
            .filter(|l| l.starts_with("uses: "))
        {
            let at = line.find('@').unwrap_or_else(|| panic!("{name}: {line}"));
            let hash: String = line[at + 1..]
                .chars()
                .take_while(|c| !c.is_whitespace())
                .collect();
            assert!(
                hash.len() == 40 && hash.chars().all(|c| c.is_ascii_hexdigit()),
                "{name}: {line} is not pinned by a full commit hash"
            );
        }
        assert_eq!(text.matches("id-token: write").count(), 1, "{name}");
        assert_eq!(text.matches("attestations: write").count(), 1, "{name}");
        let attest = &text[text.find("\n  attest:\n").unwrap()..];
        assert!(attest.contains("id-token: write") && attest.contains("attestations: write"));
        assert!(
            !attest.contains("actions/checkout@"),
            "{name}: the attest job runs no code"
        );
        assert!(attest.contains("continue-on-error: true\n"), "{name}");
        assert!(attest.contains("if: always() && github.event_name == 'workflow_dispatch'\n"));
    }
}
