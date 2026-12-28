//! The call of a policy in a started task (`spec/27 §8` rule 5, #3528), where a conformance case
//! does not reach: a chain of calls longer than the default `--task-depth`, whose program is
//! generated, and the `task switch` entries of the report (`spec/13 §6`). No native build. Every
//! package lies below a sealed directory (#1560).

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

#[path = "common/hermetic.rs"]
mod hermetic;
#[path = "common/pinned_una.rs"]
mod pinned_una;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

/// A sealed package `name` with the modules `release`, which is trusted, and `app`.
fn package(name: &str, release: &str, app: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!("una-policy-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    hermetic::seal(&base);
    let dir = base.join("p");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ita.una"),
        "ita p\n  version 0.1.0\n  edition 0.5\n\ntrusted\n  release\n\nrun\n  entry app\n  grants\n    console\n    env\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/release.una"), release).unwrap();
    std::fs::write(dir.join("src/app.una"), app).unwrap();
    let locked = una(&dir, &["ita", "lock"]);
    assert!(locked.status.success(), "{locked:?}");
    dir
}

/// Runs `una` with `args` in `dir`.
fn una(dir: &Path, args: &[&str]) -> Output {
    Command::new(pinned_una::una_with_runtime())
        .env("HOME", env!("CARGO_TARGET_TMPDIR"))
        .env("NO_COLOR", "1")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

/// Removes the sealed directory of [`package`].
fn remove(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

/// A trusted module whose policy `shown` has a `via` that starts a chain of `n` functions, none
/// of which recurses, when a `secret` constant is large. O(n) text.
fn chain(n: usize) -> String {
    let mut text = String::from(
        "trusted module release\n\nconst pin: secret Int = 5\n\npub policy shown\n  from Int\n  to Int\n  via written\n  purpose \"a test\"\n  owner tests\n\nwritten(k: Int) -> Int = if pin > 5 then f0(k) else 0\n",
    );
    for i in 1..n {
        text.push_str(&format!("\nf{}(k: Int) -> Int = f{i}(k) + 1\n", i - 1));
    }
    text.push_str(&format!("\nf{}(k: Int) -> Int = k\n", n - 1));
    text
}

const APP: &str = "module app\n\nimport release (shown)\nimport std.host (Console)\n\njob() -> Unit\n  uses @console: Console[print]\n=\n  const t = shown(1)\n  @console.print(\"after\")\n\npub main() -> Unit\n  uses @console: Console[print]\n=\n  tasks\n    start job()\n  @console.print(\"end\")\n";

#[test]
fn a_chain_of_a_via_longer_than_the_default_task_depth_counts_as_a_recursion() {
    // ADR 0117 amendment of 2026-12-11 (C): a chain up to the default is bounded, and `una run`
    // refuses a lower `--task-depth`; a longer one counts as unbounded.
    let default = una_check::types::DEFAULT_TASK_CHAIN;
    let short = package("short", &chain(default - 100), APP);
    let output = una(&short, &["check", "."]);
    assert!(output.status.success(), "{output:?}");
    remove(&short);
    let long = package("long", &chain(default + 1), APP);
    let output = una(&long, &["check", "."]);
    let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{text}");
    assert!(text.contains("[U4002]"), "{text}");
    assert!(text.contains("src/app.una:9:13"), "{text}");
    assert!(
        text.contains(&format!(
            "a chain of calls through `written`, or through code that it reaches, can be longer than the default `--task-depth`, {default}"
        )),
        "{text}"
    );
    assert!(!text.contains("can call itself"), "{text}");
    remove(&long);
    // The chain counts from the start of the task: neither half is longer than the default.
    let half = default / 2 + 100;
    let mut app = APP.replace("shown(1)", "g0(1)");
    for i in 1..half {
        app.push_str(&format!("\ng{}(k: Int) -> Int = g{i}(k) + 1\n", i - 1));
    }
    app.push_str(&format!("\ng{}(k: Int) -> Int = shown(k)\n", half - 1));
    let both = package("both", &chain(half), &app);
    let output = una(&both, &["check", "."]);
    let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{text}");
    let last = app.lines().count();
    assert!(text.contains("[U4002]"), "{text}");
    assert!(text.contains(&format!("src/app.una:{last}:")), "{text}");
    remove(&both);
    // The `via` reaches the last function of a chain that another task enters at its first.
    let last = default + 100;
    let release = chain(last).replace("then f0(k)", &format!("then f{}(k)", last - 1))
        + "\npub enter(k: Int) -> Int = f0(k)\n";
    let app = APP
        .replace("(shown)", "(enter, shown)")
        .replace("    start job()\n", "    start job()\n    start other()\n")
        + "\nother() -> Unit\n=\n  const t = enter(1)\n  unit\n";
    let entered = package("entered", &release, &app);
    let output = una(&entered, &["check", "."]);
    let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{text}");
    assert!(text.contains("[U4002]"), "{text}");
    assert!(text.contains("src/app.una:9:13"), "{text}");
    assert!(
        text.contains(&format!(
            "a chain of calls through `written`, or through code that it reaches, can be longer than the default `--task-depth`, {default}"
        )),
        "{text}"
    );
    remove(&entered);
}

#[test]
fn the_report_lists_the_policy_calls_that_the_rule_counts_at_internal() {
    // `spec/27 §8` rule 5, `spec/13 §6`. `deep` recurses and its `via` holds `internal` data: the
    // rule on depth counts its call. `flat` holds the same and does not recurse, and `both` holds
    // `secret` data too: with `public` arguments the rule counts neither. The argument of `near`
    // is `internal`, which the rule counts whatever its `via` holds.
    let policy = |name: &str, from: &str, via: &str| {
        format!(
            "pub policy {name}\n  from {from}\n  to Int\n  via {via}\n  purpose \"a test\"\n  owner tests\n\n"
        )
    };
    let release = [
        "trusted module release\n\nconst pin: secret Int = 5\n\nconst size: internal Int = 5\n\n"
            .to_owned(),
        policy("deep", "Int", "down"),
        policy("flat", "Int", "inside"),
        policy("both", "Int", "mixed"),
        policy("near", "internal Int", "close"),
        policy("sunk", "Int", "under"),
        "down(k: Int) -> Int = if k > size then 1 + down(k - 1) else 0\n\n".to_owned(),
        "inside(k: Int) -> Int = if k > size then 1 else 0\n\n".to_owned(),
        "mixed(k: Int) -> Int = if k > size + pin then 1 else 0\n\n".to_owned(),
        "close(k: internal Int) -> Int = if k > pin then 1 else 0\n\n".to_owned(),
        "under(k: Int) -> Int = if k > size + pin then 1 + under(k - 1) else 0\n".to_owned(),
    ]
    .concat();
    let app = |names: &str, calls: &str| {
        APP.replace("(shown)", names)
            .replace(
                "job() -> Unit",
                "const here: internal Int = 2\n\njob() -> Unit",
            )
            .replace("  const t = shown(1)\n  @console.print(\"after\")\n", calls)
    };
    let calls = "  @console.print(\"before\")\n  const t = flat(1)\n  const u = both(1)\n  const v = near(here)\n  const w = deep(1)\n  unit\n";
    let dir = package("report", &release, &app("(both, deep, flat, near)", calls));
    let output = una(&dir, &["--json", "report", "."]);
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let entries: Vec<(String, String, u64)> = report["information"]["timing"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            assert_eq!(entry["construct"], "task switch", "{entry}");
            (
                entry["function"].as_str().unwrap().to_owned(),
                entry["label"].as_str().unwrap().to_owned(),
                entry["site"]["start"]["line"].as_u64().unwrap(),
            )
        })
        .collect();
    let expected = [("app.job", "internal", 14), ("app.job", "internal", 15)]
        .map(|(function, label, line)| (function.to_owned(), label.to_owned(), line));
    assert_eq!(entries, expected);
    remove(&dir);
    // The same data and a recursion: the rule refuses the call.
    let calls = "  @console.print(\"before\")\n  const t = sunk(1)\n  unit\n";
    let dir = package("sunk", &release, &app("(sunk)", calls));
    let output = una(&dir, &["check", "."]);
    let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{text}");
    assert!(text.contains("[U4002]"), "{text}");
    assert!(text.contains("src/app.una:12:13"), "{text}");
    remove(&dir);
}

#[test]
fn a_function_value_in_a_via_is_named_with_its_edit() {
    // `spec/27 §11` rule 4: the checker does not follow a function value, so the message names
    // the function that uses it and what to write, and no label that the data do not have.
    let release = |body: &str| {
        format!(
            "trusted module release\n\npub policy shown\n  from Int\n  to Int\n  via written\n  purpose \"a test\"\n  owner tests\n\napply(f: fn(Int) -> Int, k: Int) -> Int = f(k)\n\nplus(n: Int) -> Int = n + 1\n\nwritten(n: Int) -> Int = {body}\n"
        )
    };
    let dir = package("value", &release("apply(plus, k: n)"), APP);
    let output = una(&dir, &["check", "."]);
    let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{text}");
    assert!(text.contains("[U4002]"), "{text}");
    assert!(text.contains("src/app.una:9:13"), "{text}");
    assert!(
        text.contains(
            "`apply` calls a function value, whose code the checker does not follow here"
        ),
        "{text}"
    );
    assert!(
        text.contains("call the function itself in place of that value"),
        "{text}"
    );
    assert!(!text.contains("restricted"), "{text}");
    assert!(!text.contains("does not see"), "{text}");
    remove(&dir);
    let dir = package("value-direct", &release("plus(n)"), APP);
    let output = una(&dir, &["check", "."]);
    assert!(output.status.success(), "{output:?}");
    remove(&dir);
}
