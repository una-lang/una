//! The call of a policy in a started task (`spec/27 §8` rule 5, #3528), where a conformance case
//! does not reach: a chain of calls longer than the default `--task-depth` or `--max-depth`, whose
//! program is generated, and the `task switch` entries of the report (`spec/13 §6`), those of the
//! policies that make requests in a program that serves included. No native build. Every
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

/// A sealed package `name` of edition `0.5` whose module `release` is trusted, with the lines
/// `more` in its `ita.una` and the modules of `files`, by their paths; not locked.
fn unlocked(name: &str, more: &str, files: &[(&str, &str)]) -> PathBuf {
    let base = std::env::temp_dir().join(format!("una-policy-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    hermetic::seal(&base);
    let dir = base.join("p");
    let manifest = format!("ita p\n  version 0.1.0\n  edition 0.5\n\n{more}");
    for (path, text) in files.iter().chain([&("ita.una", manifest.as_str())]) {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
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

/// [`APP`] with its `start` below a chain of `n` functions that `main` enters. O(n) text.
fn below(n: usize) -> String {
    let print = "  uses @console: Console[print]\n=\n";
    let mut text = APP.replace("  tasks\n    start job()\n", "  g0()\n");
    for i in 1..n {
        text.push_str(&format!("\ng{}() -> Unit\n{print}  g{i}()\n", i - 1));
    }
    text.push_str(&format!(
        "\ng{}() -> Unit\n{print}  tasks\n    start job()\n",
        n - 1
    ));
    text
}

#[test]
fn a_chain_of_a_via_longer_than_the_default_max_depth_counts_as_a_recursion() {
    // The task's own chain is 502 frames, `job`, the `via` and its 500 functions, within the
    // default `--task-depth`. Counted from the start of the run it is as long as the default
    // `--max-depth` in the first program, and one frame longer in the second.
    let default = una_check::types::DEFAULT_RUN_CHAIN;
    let fits = package("run-fits", &chain(500), &below(default - 502));
    let output = una(&fits, &["check", "."]);
    assert!(output.status.success(), "{output:?}");
    remove(&fits);
    let over = package("run-over", &chain(500), &below(default - 501));
    let output = una(&over, &["check", "."]);
    let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{text}");
    assert!(text.contains("[U4002]"), "{text}");
    assert!(text.contains("src/app.una:9:13"), "{text}");
    assert!(
        text.contains(&format!(
            "a chain of calls through `written`, or through code that it reaches, counted from the start of the run, can be longer than the default `--max-depth`, {default}"
        )),
        "{text}"
    );
    remove(&over);
}

#[test]
fn a_max_depth_below_the_chain_of_a_via_is_refused() {
    // Ten functions above the `start`, then `job`, the `via` and its 20 functions: 32 frames from
    // the start of the run, 22 from the `start`. What the `via` holds chooses its chain: with
    // either constant a lower `--max-depth` is a usage error, and 32 gives one output.
    for pin in ["5", "6"] {
        let release = chain(20).replace("Int = 5", &format!("Int = {pin}"));
        let dir = package(&format!("run-chain-{pin}"), &release, &below(10));
        for depth in ["22", "31"] {
            let output = una(&dir, &["run", ".", "--max-depth", depth]);
            assert_eq!(output.status.code(), Some(2), "{output:?}");
            assert!(output.stdout.is_empty(), "{output:?}");
            assert!(
                String::from_utf8_lossy(&output.stderr)
                    .contains(&format!("error: --max-depth {depth} is below 32,")),
                "{output:?}"
            );
        }
        let output = una(&dir, &["run", ".", "--max-depth", "32"]);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert_eq!(String::from_utf8_lossy(&output.stdout), "after\nend\n");
        remove(&dir);
    }
}

#[test]
fn the_report_lists_the_policy_calls_that_the_rule_counts_at_internal() {
    // `spec/27 §8` rule 5, `spec/13 §6`. `deep` recurses and its `via` holds `internal` data: the
    // rule on depth counts its call. `flat` holds the same and does not recurse, `both` holds
    // `secret` data too, and `near` takes an `internal` argument: what they do is one step for the
    // other tasks (rule 2), and their depth is bounded, so the report lists none of them.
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
    let expected = [("app.job", "internal", 15)]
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

/// The `task switch` entries of the report of the package in `dir`: the function, the label and
/// the line of each.
fn switches(dir: &Path) -> Vec<(String, String, u64)> {
    let output = una(dir, &["--json", "report", "."]);
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    report["information"]["timing"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|entry| entry["construct"] == "task switch")
        .map(|entry| {
            (
                entry["function"].as_str().unwrap().to_owned(),
                entry["label"].as_str().unwrap().to_owned(),
                entry["site"]["start"]["line"].as_u64().unwrap(),
            )
        })
        .collect()
}

/// A trusted module whose policy `active`, with the result `to Bool`, asks over `Http` and
/// compares with a constant at `held`.
fn asking(held: &str, to: &str) -> String {
    format!(
        "trusted module release\n\nimport std.host (Http)\n\npub policy active\n  from internal Text\n  to {to}Bool\n  via ask\n  purpose \"a test\"\n  owner tests\n\nconst pepper: {held}Text = \"pepper\"\n\nask(token: internal Text) -> {to}Bool\n  uses @http: Http[get]\n=\n  const r = attempt @http.get(\"https://idp.example.com/ask\", headers: [], key_name: None)\n  pepper == \"pepper\"\n"
    )
}

/// The lines of `ita.una` of a program with a `serve` section, after its `trusted` one.
const SECTION: &str = "run\n  grants\n    serve \"http://127.0.0.1:8099\"\n    http \"https://idp.example.com\" get\n\nserve\n  module app\n";

/// The lines of a program whose entry is `main`.
const ENTRY: &str = "run\n  entry app\n  grants\n    console\n    serve \"http://127.0.0.1:8099\"\n    http \"https://idp.example.com\" get\n";

/// A `handle` that calls `active` at line 9.
const HANDLE: &str = r#"module app

import release (active)
import std.host (Http, Reply, Request)

pub handle(request: internal Request) -> internal Reply
  uses @http: Http[get]
=
  const ok = active(request.body)
  Reply(status: 200, headers: [], body: if ok then "yes" else "no")
"#;

/// The same call at line 11, under a program counter at `internal`.
const HANDLE_UNDER: &str = r#"module app

import release (active)
import std.host (Http, Reply, Request)

pub handle(request: internal Request) -> internal Reply
  uses @http: Http[get]
=
  var body: internal Text = "none"
  if request.body != ""
    const ok = active(request.body)
    body = if ok then "yes" else "no"
  Reply(status: 200, headers: [], body: body)
"#;

/// A server written with `next`, whose tasks call `active` at line 15.
const POOL: &str = r#"module app

import release (active)
import std.host (Http, HttpServer, Reply)

worker(n: Int) -> Unit
  uses @server: HttpServer[next, reply]
  uses @http: Http[get]
  diverges
=
  for ever
    const next = attempt @server.next()
    when next
      is Ok(exchange) ->
        const ok = active(exchange.request.body)
        const body = if ok then "yes" else "no"
        @server.reply(to: exchange.right, reply: Reply(status: 200, headers: [], body: body))
          if error use unit
      is Err(failure) -> unit

pub main() -> Unit
  uses @server: HttpServer[next, reply]
  uses @http: Http[get]
  diverges
=
  tasks
    start worker(1)
    start worker(2)
"#;

/// Tasks that call `active` in a program that does not serve, though it names a kind of the
/// server.
const NO_SERVER: &str = r#"module app

import release (active)
import std.host (Console, Http, Reply)

ask(n: Int) -> Unit
  uses @console: Console[print]
  uses @http: Http[get]
=
  const ok = active("{n}")
  @console.print("{n}")

pub main() -> Unit
  uses @console: Console[print]
  uses @http: Http[get]
=
  tasks
    start ask(1)
    start ask(2)
"#;

/// An entry of the report: the function, its label, and its line.
type Entry = (&'static str, &'static str, u64);

/// A case: its name, `lines`, `app`, `held` and `to`, and the entry that the report holds.
type Case<'a> = (&'a str, &'a str, &'a str, &'a str, &'a str, Option<Entry>);

#[test]
fn a_policy_that_makes_requests_in_a_program_that_serves_is_listed_at_what_its_via_holds() {
    // `spec/27 §8` rule 5, `spec/13 §6`: while a request of a `via` waits, other tasks run, so
    // the entry has all that the `via` can hold, joined with the program counter of the call.
    let no_server = ENTRY.replace("    serve \"http://127.0.0.1:8099\"\n", "");
    let cases: [Case<'_>; 7] = [
        (
            "section",
            SECTION,
            HANDLE,
            "secret ",
            "",
            Some(("app.handle", "secret", 9)),
        ),
        (
            "section-internal",
            SECTION,
            HANDLE,
            "internal ",
            "",
            Some(("app.handle", "internal", 9)),
        ),
        (
            "section-under",
            SECTION,
            HANDLE_UNDER,
            "secret ",
            "internal ",
            Some(("app.handle", "secret", 11)),
        ),
        (
            "section-public-under",
            SECTION,
            HANDLE_UNDER,
            "",
            "internal ",
            Some(("app.handle", "internal", 11)),
        ),
        (
            "pool",
            ENTRY,
            POOL,
            "secret ",
            "",
            Some(("app.worker", "secret", 15)),
        ),
        ("no-server", &no_server, NO_SERVER, "secret ", "", None),
        (
            "no-server-internal",
            &no_server,
            NO_SERVER,
            "internal ",
            "",
            None,
        ),
    ];
    for (name, lines, app, held, to, expected) in cases {
        let release = asking(held, to);
        let dir = unlocked(
            name,
            &format!("trusted\n  release\n\n{lines}"),
            &[("src/release.una", &release), ("src/app.una", app)],
        );
        let locked = una(&dir, &["ita", "lock"]);
        assert!(locked.status.success(), "{name}: {locked:?}");
        let expected: Vec<(String, String, u64)> = expected
            .into_iter()
            .map(|(function, label, line)| (function.to_owned(), label.to_owned(), line))
            .collect();
        assert_eq!(switches(&dir), expected, "{name}");
        remove(&dir);
    }
}

#[test]
fn a_library_s_policy_that_makes_requests_is_listed_where_a_program_that_serves_calls_it() {
    let release = asking("secret ", "");
    let library = "ita util\n  version 0.1.0\n  edition 0.5\n\ntrusted\n  release\n";
    let app = HANDLE
        .replace("import release (active)\n", "")
        .replace("Request)\n", "Request)\nimport util.release (active)\n")
        .replace(
            "active(request.body)",
            "active(request.body) with @http = @http",
        );
    let dir = unlocked(
        "library",
        &format!(
            "needs\n  util from path \"deps/util\"\n    accept name\n    may Http[get]\n\ntrust\n  util modules release\n    may Http[get]\n\n{SECTION}"
        ),
        &[
            ("src/app.una", &app),
            ("deps/util/ita.una", library),
            ("deps/util/src/release.una", &release),
        ],
    );
    // Alone, the library serves nothing.
    let alone = dir.join("deps/util");
    let locked = una(&alone, &["ita", "lock"]);
    assert!(locked.status.success(), "{locked:?}");
    assert!(switches(&alone).is_empty());
    // The lock names the digest to accept.
    let asked = una(&dir, &["ita", "lock"]);
    let text = String::from_utf8_lossy(&asked.stdout) + String::from_utf8_lossy(&asked.stderr);
    let digest = text
        .split_whitespace()
        .find(|word| word.starts_with("util@sha256:"))
        .unwrap()
        .to_owned();
    let locked = una(
        &dir,
        &[
            "ita",
            "lock",
            "--accept-authority",
            "util",
            "--accept-trust",
            &digest,
        ],
    );
    assert!(locked.status.success(), "{locked:?}");
    assert_eq!(
        switches(&dir),
        [("app.handle".to_owned(), "secret".to_owned(), 9)]
    );
    remove(&dir);
}

#[test]
fn a_policy_of_unbounded_depth_outside_started_tasks_is_not_listed() {
    // Past the limit it ends the whole run, and its work is one step for the tasks.
    let release = "trusted module release\n\nconst pin: secret Int = 5\n\npub policy shown\n  from Int\n  to Int\n  via down\n  purpose \"a test\"\n  owner tests\n\ndown(k: Int) -> Int = if k > pin then 1 + down(k - 1) else 0\n";
    let app = "module app\n\nimport release (shown)\nimport std.host (Console)\n\njob() -> Unit\n  uses @console: Console[print]\n=\n  @console.print(\"job\")\n\npub main() -> Unit\n  uses @console: Console[print]\n=\n  const t = shown(1)\n  tasks\n    start job()\n  @console.print(\"end\")\n";
    let dir = package("outside", release, app);
    assert!(switches(&dir).is_empty());
    remove(&dir);
}

#[test]
fn the_refusal_of_a_policy_s_argument_names_the_depth_of_its_via() {
    // Above `internal`, the argument is refused for what the depth of the `via`'s calls could
    // do; the place of the call, a program counter above `internal`, for the order, as before.
    let release = "trusted module release\n\npub policy shown\n  from secret Int\n  to Int\n  via kept\n  purpose \"a test\"\n  owner tests\n\nkept(k: secret Int) -> Int = 0\n";
    let app = APP
        .replace(
            "job() -> Unit",
            "const pin: secret Int = 5\n\njob() -> Unit",
        )
        .replace("shown(1)", "shown(pin)");
    let dir = package("argument", release, &app);
    let output = una(&dir, &["check", "."]);
    let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{text}");
    assert!(text.contains("[U4002]"), "{text}");
    assert!(text.contains("src/app.una:11:13"), "{text}");
    assert!(
        text.contains(
            "the `via` of `shown` works on `secret` data that this call gives it, in a program that starts tasks; how deep its calls go could decide whether the task's later effects happen"
        ),
        "{text}"
    );
    remove(&dir);
}
