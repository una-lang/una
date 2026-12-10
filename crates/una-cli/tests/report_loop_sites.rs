//! The build report's sites inside loops (`spec/07 §5` rule 5, `spec/06 §6`, #2906): a policy
//! call in the `on stop` block of a `for ever`, or in the condition of a `for until`, is listed
//! in the Information section like one in a plain body, and a `checked` in a `for until`
//! condition is counted in the Escapes section. Each site is listed once. No native build; the
//! conformance case `report_loop_sites` is the package.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

#[path = "common/hermetic.rs"]
mod hermetic;
#[path = "common/pinned_una.rs"]
mod pinned_una;

use std::process::Command;

use serde_json::Value;

/// The JSON build report of the conformance case `report_loop_sites`.
fn report() -> Value {
    let dir = hermetic::repository().join("tests/conformance/security/report_loop_sites");
    let output = Command::new(pinned_una::una_with_runtime())
        .env("HOME", env!("CARGO_TARGET_TMPDIR"))
        .env("NO_COLOR", "1")
        .args(["--json", "report", "."])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn policy_calls_in_on_stop_and_until_are_listed_once_each() {
    let report = report();
    let calls: Vec<String> = report["information"]["policy_calls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|call| {
            assert_eq!(
                call["purpose"],
                "the size of a batch, which the operator sees"
            );
            assert_eq!(call["owner"], "operations");
            format!(
                "{} {}:{}:{}",
                call["policy"].as_str().unwrap(),
                call["site"]["file"].as_str().unwrap(),
                call["site"]["start"]["line"],
                call["site"]["start"]["col"]
            )
        })
        .collect();
    assert_eq!(
        calls,
        [
            // `in_body`, listed before #2906 as well.
            "app.keys.reveal src/app/main.una:10:37",
            // The `on stop` block of `in_on_stop`.
            "app.keys.reveal src/app/main.una:19:13",
            // The `for until` condition of `in_until`.
            "app.keys.reveal src/app/main.una:25:18",
        ]
    );
}

#[test]
fn checked_in_an_until_condition_is_counted() {
    let report = report();
    let escapes = report["escapes"]["checked"].as_array().unwrap();
    assert_eq!(escapes.len(), 1, "{escapes:?}");
    assert_eq!(escapes[0]["module"], "app.main");
    assert_eq!(escapes[0]["count"], 1);
    assert_eq!(escapes[0]["budget"], 1);
}
