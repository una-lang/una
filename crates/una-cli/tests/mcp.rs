//! `una mcp` (ADR 0150): sessions with the binary itself. Each tool's document equals what
//! `una --json` prints in the root, nothing outside the root is read or written, and a cancelled
//! call leaves no solver behind. Tier 1 needs the pinned Z3.
#![cfg(unix)]
// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

#[path = "common/pinned_una.rs"]
mod pinned_una;

#[path = "common/stand_in.rs"]
mod stand_in;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Output, Stdio};
use std::time::{Duration, Instant, SystemTime};

use pretty_assertions::assert_eq;
use serde_json::{Value, json};

/// How long a test waits for something that another process does.
const PATIENCE: Duration = Duration::from_secs(60);

fn repository() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A fresh directory named `name`, in its canonical form.
fn fresh(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("mcp-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

/// A package at `dir` of edition 0.1, with the repository's lock and `src/app.una`.
fn package(dir: &Path, text: &str) {
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("una.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"0.1\"\n",
    )
    .unwrap();
    std::fs::copy(
        repository().join("verification.lock"),
        dir.join("verification.lock"),
    )
    .unwrap();
    std::fs::write(dir.join("src/app.una"), text).unwrap();
}

const CLEAN: &str = "module app\n\npub one() -> Int = 1\n";
/// Not in canonical form.
const UNFORMATTED: &str = "module app\n\npub one() -> Int =   1\n";
const PROVEN: &str =
    "module app\n\npub kind Pos = Int where it > 0\n\npub next(n: Pos) -> Pos = n + 1\n";
const REFUTED: &str =
    "module app\n\npub kind Pos = Int where it > 0\n\npub back(n: Pos) -> Pos = n - 1\n";

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        if name == ".una" {
            continue;
        }
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &to.join(name));
        } else {
            std::fs::copy(entry.path(), to.join(name)).unwrap();
        }
    }
}

fn una(root: &Path) -> Command {
    let mut command = Command::new(pinned_una::una_with_runtime());
    command
        .current_dir(root)
        .env("HOME", env!("CARGO_TARGET_TMPDIR"))
        .env_remove("UNA_PROOF_KEY")
        .env_remove("UNA_SOLVER_STAND_IN");
    command
}

/// `una --json args` in `root`.
fn cli(root: &Path, args: &[&str]) -> Output {
    una(root).arg("--json").args(args).output().unwrap()
}

struct Session {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    next: u64,
}

impl Session {
    fn start(root: &Path, flags: &[&str]) -> Session {
        let mut command = una(root);
        command.arg("mcp").args(flags);
        Session::of(command)
    }

    fn of(mut command: Command) -> Session {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        Session {
            stdin: child.stdin.take(),
            stdout: BufReader::new(child.stdout.take().unwrap()),
            child,
            next: 0,
        }
    }

    fn send(&mut self, message: &Value) {
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{message}").unwrap();
        stdin.flush().unwrap();
    }

    fn receive(&mut self) -> Value {
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap_or_else(|error| panic!("{error}: {line:?}"))
    }

    /// Sends a request of the current revision and returns its id.
    fn ask(&mut self, method: &str, mut params: Value) -> u64 {
        self.next += 1;
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": {},
        });
        self.send(
            &json!({ "jsonrpc": "2.0", "id": self.next, "method": method, "params": params }),
        );
        self.next
    }

    /// The response to a call of `tool`.
    fn call(&mut self, tool: &str, arguments: Value) -> Value {
        let id = self.ask(
            "tools/call",
            json!({ "name": tool, "arguments": arguments }),
        );
        let response = self.receive();
        assert_eq!(response["id"], id);
        response
    }

    /// Closes the input and returns the exit code and what the server wrote to stderr.
    fn finish(mut self) -> (Option<i32>, String) {
        self.stdin = None;
        let mut rest = String::new();
        self.stdout.read_to_string(&mut rest).unwrap();
        assert_eq!(rest, "");
        let mut stderr = String::new();
        self.child
            .stderr
            .take()
            .unwrap()
            .read_to_string(&mut stderr)
            .unwrap();
        (self.child.wait().unwrap().code(), stderr)
    }
}

/// Asserts that `response` holds what the command printed: its document, the same bytes as
/// text, and `isError` by its exit code.
fn assert_same(response: &Value, output: &Output, what: &str) {
    let document = String::from_utf8(output.stdout.clone()).unwrap();
    let result = &response["result"];
    assert_eq!(
        result["content"][0]["text"].as_str(),
        Some(document.trim_end_matches('\n')),
        "{what}"
    );
    let document: Value = serde_json::from_str(&document).unwrap();
    assert_eq!(result["structuredContent"], document, "{what}");
    assert_eq!(
        result["isError"],
        json!(output.status.code() != Some(0)),
        "{what}"
    );
}

/// Every file below `dir` with its bytes and its modification time, the proof cache apart.
fn state(dir: &Path) -> BTreeMap<PathBuf, (Vec<u8>, SystemTime)> {
    let mut found = BTreeMap::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.file_name().is_some_and(|name| name == ".una") {
            continue;
        }
        if path.is_dir() {
            found.extend(state(&path));
        } else {
            let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
            found.insert(path.clone(), (std::fs::read(&path).unwrap(), modified));
        }
    }
    found
}

/// The refusal document of a usage error.
fn refusal(response: &Value) -> &Value {
    let result = &response["result"];
    assert_eq!(result["isError"], true, "{response}");
    let document = &result["structuredContent"];
    assert_eq!(document["schema"], "una.mcp-refusal/1", "{response}");
    document
}

/// The examples, a refuted obligation, a package that is not formatted and one that is not
/// there, each through every tool that takes a path.
#[test]
fn every_tool_gives_the_document_of_its_command() {
    let root = fresh("equality");
    copy(&repository().join("examples"), &root);
    package(&root.join("refuted"), REFUTED);
    package(&root.join("unformatted"), UNFORMATTED);
    package(&root.join("broken"), "module app\n\npub one( = 1\n");
    let before = state(&root);
    let mut names: Vec<String> = std::fs::read_dir(&root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| root.join(name).join("src").is_dir())
        .collect();
    names.sort();
    assert!(names.len() > 5, "{names:?}");
    names.push("unformatted/src/app.una".to_owned());
    names.push("hello/ita.una".to_owned());
    let mut session = Session::start(&root, &[]);
    for name in names.iter().map(String::as_str) {
        for (tool, arguments, args) in [
            ("check", json!({ "path": name }), vec!["check", name]),
            (
                "check",
                json!({ "path": name, "tier": 0 }),
                vec!["check", name, "--tier", "0"],
            ),
            (
                "fix",
                json!({ "path": name, "tier": 0 }),
                vec!["fix", name, "--tier", "0", "--dry-run"],
            ),
            ("fmt", json!({ "path": name }), vec!["fmt", "--check", name]),
        ] {
            let response = session.call(tool, arguments);
            assert_same(&response, &cli(&root, &args), &format!("{args:?}"));
        }
    }
    let refuted = session.call("check", json!({ "path": "refuted" }));
    assert_eq!(
        refuted["result"]["structuredContent"]["diagnostics"][0]["code"],
        "U5001"
    );
    for code in ["U0001", "U7018"] {
        let response = session.call("explain", json!({ "code": code }));
        assert_same(&response, &cli(&root, &["explain", code]), code);
    }
    let response = session.call("version", json!({}));
    assert_same(&response, &cli(&root, &["--version"]), "version");
    // A usage error is a refusal with the message of stderr, and no kind of the confinement.
    for (tool, arguments, args) in [
        ("check", json!({ "path": "." }), vec!["check", "."]),
        ("explain", json!({ "code": "X1" }), vec!["explain", "X1"]),
        // What looks like an option is an argument.
        (
            "explain",
            json!({ "code": "--help" }),
            vec!["explain", "--", "--help"],
        ),
    ] {
        let response = session.call(tool, arguments);
        let output = cli(&root, &args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        let document = refusal(&response);
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert_eq!(document["message"], stderr.trim_end(), "{args:?}");
        assert_eq!(document.get("kind"), None);
    }
    assert_eq!(session.finish(), (Some(0), String::new()));
    // Nothing was written without `write: true` (conformance test 2).
    assert_eq!(state(&root), before);
}

#[test]
fn an_unknown_obligation_is_an_error() {
    let root = fresh("unknown");
    package(&root, PROVEN);
    let mut session = Session::start(&root, &["--solver-wallclock", "0"]);
    let response = session.call("check", json!({}));
    let output = cli(&root, &["check", "--solver-wallclock", "0"]);
    assert_same(&response, &output, "wallclock 0");
    let result = &response["result"];
    assert_eq!(result["isError"], true);
    assert_eq!(
        result["structuredContent"]["diagnostics"][0]["code"],
        "U5002"
    );
    assert_eq!(session.finish().0, Some(0));
}

#[test]
fn a_write_is_what_the_command_writes() {
    let root = fresh("write");
    for name in ["served", "command"] {
        package(&root.join(name).join("fmt"), UNFORMATTED);
        package(&root.join(name).join("fix"), UNFORMATTED);
    }
    let mut session = Session::start(&root.join("served"), &[]);
    for tool in ["fmt", "fix"] {
        let response = session.call(tool, json!({ "path": tool, "write": true }));
        let output = cli(&root.join("command"), &[tool, tool]);
        assert_same(&response, &output, tool);
        let module = format!("{tool}/src/app.una");
        let written = std::fs::read_to_string(root.join("served").join(&module)).unwrap();
        assert_eq!(written, CLEAN);
        let expected = std::fs::read_to_string(root.join("command").join(&module)).unwrap();
        assert_eq!(written, expected);
    }
    assert_eq!(session.finish(), (Some(0), String::new()));
}

/// Rule 2.7: a manifest or a lock is never written, by its name or through a link.
#[test]
fn a_manifest_or_a_lock_is_never_written() {
    let root = fresh("manifest");
    let pkg = root.join("pkg");
    copy(&repository().join("examples/hello"), &pkg);
    // Valid, and not in canonical form.
    let manifest = std::fs::read_to_string(pkg.join("ita.una")).unwrap() + "\n\n";
    std::fs::write(pkg.join("ita.una"), manifest).unwrap();
    let linked = root.join("linked");
    package(&linked, CLEAN);
    std::fs::write(
        linked.join("ita.lock"),
        "module other\n\npub two() -> Int =   2\n",
    )
    .unwrap();
    symlink("../ita.lock", linked.join("src/other.una")).unwrap();
    let before = state(&root);
    let mut session = Session::start(&root, &[]);
    for (tool, path) in [
        ("fmt", "pkg/ita.una"),
        ("fmt", "linked/src/other.una"),
        ("fix", "linked/src/other.una"),
        ("fmt", "linked"),
        ("fix", "linked"),
    ] {
        let response = session.call(tool, json!({ "path": path, "write": true }));
        assert_eq!(refusal(&response)["kind"], "not-a-module", "{tool} {path}");
    }
    assert_eq!(session.finish().0, Some(0));
    assert_eq!(state(&root), before);
}

/// R1 to R3: a refused argument is -32602, and nothing runs or is written.
#[test]
fn an_argument_that_leaves_the_root_is_refused() {
    let base = fresh("arguments");
    package(&base.join("outside"), UNFORMATTED);
    let root = base.join("root");
    package(&root.join("pkg"), CLEAN);
    symlink("../outside", root.join("link")).unwrap();
    symlink("/", root.join("top")).unwrap();
    let before = state(&base.join("outside"));
    let absolute = base.join("outside").display().to_string();
    let mut session = Session::start(&root, &[]);
    for path in [
        absolute.as_str(),
        "../outside",
        "pkg/../../outside",
        "link",
        "link/src/app.una",
        "top/etc",
        "pkg//src",
        "",
        "gone",
        "C:\\x",
        "\\\\host\\share",
    ] {
        for tool in ["check", "fix", "fmt"] {
            let mut arguments = json!({ "path": path });
            if tool != "check" {
                arguments["write"] = json!(true);
            }
            let response = session.call(tool, arguments);
            assert_eq!(
                response["error"]["code"], -32602,
                "{tool} {path}: {response}"
            );
        }
    }
    for arguments in [
        json!({ "tier": 2 }),
        json!({ "solver_wallclock": 1 }),
        json!({ "timings": "x" }),
    ] {
        let response = session.call("check", arguments);
        assert_eq!(response["error"]["code"], -32602, "{response}");
    }
    assert_eq!(session.finish(), (Some(0), String::new()));
    assert_eq!(state(&base.join("outside")), before);
}

/// R4: a link out of the root inside a package, where the CLI follows it; and a path dependency
/// outside the root (rule 2.4).
#[test]
fn a_package_that_leads_outside_the_root_is_refused() {
    let base = fresh("links");
    let root = base.join("root");
    package(&root.join("pkg"), CLEAN);
    package(&root.join("inside"), CLEAN);
    std::fs::write(
        base.join("other.una"),
        "module other\n\npub two() -> Int = 2\n",
    )
    .unwrap();
    symlink("../../../other.una", root.join("pkg/src/other.una")).unwrap();
    symlink("app.una", root.join("inside/src/again.una")).unwrap();
    // A package of edition 0.4 whose path dependency lies beside the root.
    copy(&repository().join("examples/hello"), &root.join("needs"));
    copy(&repository().join("examples/hello"), &base.join("dep"));
    let manifest = root.join("needs/ita.una");
    std::fs::write(
        &manifest,
        "ita hello\n  version 0.1.0\n  edition 0.5\n\nneeds\n  dep from path \"../../dep\"\n",
    )
    .unwrap();
    assert_eq!(cli(&root, &["check", "pkg"]).status.code(), Some(0));
    let mut session = Session::start(&root, &[]);
    for (tool, path) in [
        ("check", "pkg"),
        ("fix", "pkg"),
        ("fmt", "pkg"),
        ("check", "needs"),
    ] {
        let response = session.call(tool, json!({ "path": path }));
        let document = refusal(&response);
        assert_eq!(document["kind"], "outside-root", "{tool} {path}");
        let message = document["message"].as_str().unwrap();
        assert!(message.contains("outside the server's root"), "{message}");
    }
    // A link that stays inside is followed, as the CLI follows it.
    let response = session.call("check", json!({ "path": "inside" }));
    assert_same(&response, &cli(&root, &["check", "inside"]), "inside");
    assert_eq!(session.finish().0, Some(0));
}

/// R5: a file whose manifest lies above the root.
#[test]
fn a_file_of_a_package_above_the_root_is_refused() {
    let base = fresh("above");
    package(&base, CLEAN);
    let root = base.join("src");
    assert_eq!(cli(&root, &["check", "app.una"]).status.code(), Some(0));
    let mut session = Session::start(&root, &[]);
    for tool in ["check", "fix", "fmt"] {
        let response = session.call(tool, json!({ "path": "app.una" }));
        let document = refusal(&response);
        assert_eq!(document["kind"], "manifest-above-root", "{tool}");
    }
    assert_eq!(session.finish().0, Some(0));
    // From the package's own directory, the same file is checked.
    let mut session = Session::start(&base, &[]);
    let response = session.call("check", json!({ "path": "src/app.una" }));
    assert_same(&response, &cli(&base, &["check", "src/app.una"]), "inside");
    assert_eq!(session.finish().0, Some(0));
}

#[test]
fn a_root_that_confines_nothing_is_refused_at_the_start() {
    let dir = fresh("roots");
    let home = dir.join("home");
    std::fs::create_dir_all(home.join("project")).unwrap();
    std::fs::write(dir.join("file"), "x").unwrap();
    symlink("home", dir.join("alias")).unwrap();
    let start = |root: &str| {
        una(&dir)
            .env("HOME", &home)
            .args(["mcp", root])
            .stdin(Stdio::null())
            .output()
            .unwrap()
    };
    for root in ["/", "home", "alias", "home/project/..", "file", "gone"] {
        let output = start(root);
        assert_eq!(output.status.code(), Some(2), "{root}");
        assert!(output.stdout.is_empty(), "{root}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.starts_with("error: the root "), "{root}: {stderr}");
    }
    assert_eq!(start("home/project").status.code(), Some(0));
    // Without a home directory to compare it with, no root is taken.
    for home in [None, Some("")] {
        let mut command = una(&dir);
        match home {
            None => command.env_remove("HOME"),
            Some(home) => command.env("HOME", home),
        };
        let output = command
            .args(["mcp", "home/project"])
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{home:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.starts_with("error: `HOME` is not set"), "{stderr}");
    }
}

/// The limits that the person who starts the server sets, on both sides of their ranges.
#[test]
fn a_limit_outside_its_range_is_refused_at_the_start() {
    let dir = fresh("limits");
    for (option, value, code) in [
        ("--solver-memory", "255", 2),
        ("--solver-memory", "256", 0),
        ("--solver-memory", "1048576", 0),
        ("--solver-memory", "1048577", 2),
        ("--call-timeout", "0", 2),
        ("--call-timeout", "1", 0),
        ("--call-timeout", "86400", 0),
        ("--call-timeout", "86401", 2),
    ] {
        let output = una(&dir)
            .args(["mcp", option, value])
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(code), "{option} {value}");
    }
}

/// Rule 5.2: a call whose package takes longer than the limit to check ends with the limit's
/// error and never before the limit, with no solver to stop, and the next call is served. The
/// package grows until its check takes that long on the machine of the test. That the work
/// stops at the next question, and asks one for each module, is counted in `src/mcp.rs`
/// (`the_work_on_each_module_asks_first`).
#[test]
fn a_slow_package_ends_at_the_time_limit_and_the_next_call_is_served() {
    let root = fresh("slow");
    package(&root, CLEAN);
    let mut session = Session::start(&root, &["--call-timeout", "1"]);
    let mut modules = 0;
    let (mut size, mut stopped) = (200, None);
    while stopped.is_none() {
        assert!(size < 10_000, "a check of {modules} modules took no second");
        for at in modules..size {
            let mut text = format!("module m{at}\n");
            for f in 0..100 {
                text.push_str(&format!(
                    "\npub f{f}(a: Int, b: Int) -> Int = a + b + {f}\n"
                ));
            }
            std::fs::write(root.join(format!("src/m{at}.una")), text).unwrap();
        }
        modules = size;
        size *= 2;
        let start = Instant::now();
        let response = session.call("check", json!({ "tier": 0 }));
        if response.get("error").is_some() {
            stopped = Some((response, start.elapsed()));
        }
    }
    let (response, took) = stopped.unwrap();
    assert_eq!(response["error"]["code"], -32800, "{response}");
    let message = response["error"]["message"].as_str().unwrap();
    assert!(message.contains("time limit of 1 s"), "{message}");
    assert!(took >= Duration::from_secs(1), "{took:?}");
    let next = session.call("version", json!({}));
    assert_eq!(next["result"]["isError"], false, "{next}");
    assert_eq!(session.finish(), (Some(0), String::new()));
}

/// Rule 3.4 and U7018, on the process's own streams.
#[test]
fn a_message_past_a_bound_is_reported_on_stderr_only() {
    let root = fresh("bounds");
    let mut session = Session::start(&root, &["--json"]);
    session.send(&json!([vec![0; 3_000]]));
    let id = session.ask("ping", json!({}));
    assert_eq!(session.receive()["id"], id);
    let (code, stderr) = session.finish();
    assert_eq!(code, Some(1));
    let diagnostic: Value = serde_json::from_str(stderr.trim_end()).unwrap();
    assert_eq!(diagnostic["code"], "U7018");
    assert_eq!(
        diagnostic["limit"],
        json!({ "name": "MAX_VALUES", "bound": 2_048, "seen": 2_049 })
    );
    let session = Session::start(&root, &[]);
    let mut stdin = session.stdin.as_ref().unwrap();
    stdin.write_all(b"Content-Length: 2\r\n").unwrap();
    let (code, stderr) = session.finish();
    assert_eq!(code, Some(1));
    assert!(
        stderr.starts_with("error[U7018]: una mcp stopped"),
        "{stderr}"
    );
}

/// Conformance test 4: an internal compiler error is answered with its U8001 document, and the
/// server then exits with code 3. The test hook makes every canonical form one that does not
/// parse; `crates/una-mcp/tests/session.rs` has the case of a panic.
#[test]
fn an_internal_error_is_answered_before_the_server_exits_with_3() {
    let root = fresh("internal");
    package(&root, UNFORMATTED);
    let before = state(&root);
    let mut command = una(&root);
    command.arg("mcp").env("UNA_TEST_UNPARSABLE_CANONICAL", "1");
    let mut session = Session::of(command);
    let response = session.call("fmt", json!({ "write": true }));
    let result = &response["result"];
    assert_eq!(result["isError"], true);
    let diagnostics = result["structuredContent"]["diagnostics"]
        .as_array()
        .unwrap();
    assert!(
        diagnostics.iter().any(|d| d["code"] == "U8001"),
        "{response}"
    );
    // The server ends on its own, its input still open.
    assert_eq!(session.child.wait().unwrap().code(), Some(3));
    assert_eq!(state(&root), before);
}

/// Conformance test 3: `notifications/cancelled` during tier 1 ends the solver child, and the
/// call gets no response, while the next one is served. A run whose stand-in missed its handshake is run again
/// (`common/stand_in.rs`).
#[test]
fn a_cancelled_call_leaves_no_solver_behind() {
    let mut late = Vec::new();
    while late.len() < stand_in::ATTEMPTS {
        match cancel_attempt(late.len()) {
            Ok(()) => return,
            Err(response) => late.push(response),
        }
    }
    panic!("no run reached its solver: {late:?}");
}

/// One run: `Err` with the response when the check ended before it was cancelled, by a late
/// handshake.
fn cancel_attempt(attempt: usize) -> Result<(), String> {
    let root = fresh(&format!("cancel{attempt}"));
    package(&root, PROVEN);
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let pids = root.join("pids");
    let staged = bin.join("z3.staged");
    std::fs::write(
        &staged,
        format!(
            "#!/bin/sh\necho \"$1\"\necho $$ >> '{}'\nexec /bin/sleep 600\n",
            pids.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::rename(&staged, bin.join("z3")).unwrap();
    let mut command = una(&root);
    command
        .arg("mcp")
        .env("UNA_SOLVER_STAND_IN", bin.join("z3"));
    let mut session = Session::of(command);
    let id = session.ask("tools/call", json!({ "name": "check" }));
    let deadline = Instant::now() + PATIENCE;
    while std::fs::read_to_string(&pids)
        .unwrap_or_default()
        .is_empty()
    {
        if Instant::now() > deadline {
            let _ = session.child.kill();
            return Err("the solver never started".to_owned());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    // The server answers while the call runs.
    let ping = session.ask("ping", json!({}));
    let answer = session.receive();
    if answer["id"] == id {
        let _ = session.child.kill();
        return Err(answer.to_string());
    }
    assert_eq!(answer["id"], ping);
    session.send(&json!({
        "jsonrpc": "2.0",
        "method": "notifications/cancelled",
        "params": { "requestId": id },
    }));
    // The next line answers the next call, which starts once the cancelled one has ended.
    let next = session.ask("tools/call", json!({ "name": "version" }));
    let response = session.receive();
    if response["id"] == id {
        let _ = session.child.kill();
        return Err(response.to_string());
    }
    assert_eq!(response["id"], next);
    assert_eq!(response["result"]["isError"], false, "{response}");
    let alive = |pid: &str| {
        Command::new("kill")
            .args(["-0", pid])
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
    };
    // The solver was killed and waited for before the next call.
    for pid in std::fs::read_to_string(&pids).unwrap().lines() {
        assert!(!alive(pid), "solver {pid} is still running");
    }
    assert_eq!(session.finish().0, Some(0));
    Ok(())
}

/// `program` in `own/root` under a profile that denies the network and, as a solver child
/// requires of an outer sandbox (ADR 0124 rule 7), every write outside `own`. With `kill`, the
/// system ends a process at once when it asks for the network, so that a use fails the test
/// even where the code ignores the error. The system's log socket is denied without the kill:
/// `sandbox_init` writes there when the outer sandbox refuses the child's own profile.
#[cfg(target_os = "macos")]
fn without_network(own: &Path, kill: bool, program: &Path) -> Command {
    let signal = if kill {
        " (with send-signal SIGKILL)"
    } else {
        ""
    };
    let profile = format!(
        "(version 1)(allow default)(deny network*{signal})\
         (deny network-outbound (literal \"/private/var/run/syslog\"))\
         (deny file-write*)(allow file-write* (subpath \"{}\"))\
         (allow file-write* (literal \"/dev/null\") (literal \"/dev/tty\") (literal \"/dev/dtracehelper\"))",
        own.display()
    );
    let mut command = Command::new("/usr/bin/sandbox-exec");
    command
        .arg("-p")
        .arg(profile)
        .arg(program)
        .current_dir(own.join("root"))
        .env("HOME", own.join("home"))
        .env("TMPDIR", own.join("tmp"))
        .env_remove("UNA_PROOF_KEY")
        .env_remove("UNA_SOLVER_STAND_IN");
    command
}

/// `una --json args` in `own/root` with the home of the sandboxed session, and no sandbox.
#[cfg(target_os = "macos")]
fn unconfined(own: &Path, args: &[&str]) -> Output {
    una(&own.join("root"))
        .env("HOME", own.join("home"))
        .arg("--json")
        .args(args)
        .output()
        .unwrap()
}

/// Conformance test 6: a session under a sandbox profile that denies the network gives the
/// documents of the commands, with every tool and with proofs that start the solver. The first
/// session starts with an empty home, under a profile that only denies; the second runs under
/// the one that also kills.
#[cfg(target_os = "macos")]
#[test]
fn a_session_needs_no_network() {
    use std::os::unix::process::ExitStatusExt;

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    let netcat = Path::new("/usr/bin/nc");
    let connect = ["-z", "-w", "5", "127.0.0.1", port.as_str()];
    let open = Command::new(netcat).args(connect).output().unwrap();
    assert!(open.status.success(), "{open:?}");

    for kill in [false, true] {
        let own = fresh(if kill { "network-kill" } else { "network-deny" });
        let root = own.join("root");
        package(&root.join("proven"), PROVEN);
        package(&root.join("refuted"), REFUTED);
        for dir in ["home", "tmp"] {
            std::fs::create_dir(own.join(dir)).unwrap();
        }
        // The control: the same connection, which succeeds above, fails under the profile.
        let control = without_network(&own, kill, netcat)
            .args(connect)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&control.stderr);
        if stderr.starts_with("sandbox-exec: sandbox_apply") {
            #[allow(clippy::disallowed_methods)]
            let skip = std::env::var_os("UNA_SKIP_NESTED_SANDBOX_TESTS").is_some_and(|v| v == "1");
            assert!(skip, "a sandbox refuses the nested one: {stderr}");
            let _ = writeln!(
                std::io::stderr(),
                "skipped (UNA_SKIP_NESTED_SANDBOX_TESTS=1): {stderr}"
            );
            return;
        }
        if kill {
            assert_eq!(control.status.signal(), Some(9), "{control:?}");
            // `una` makes its proof key with a hard link, and macOS also ends a process that
            // makes one under a profile whose network rule kills; so the key is made before
            // this session, and the first one, which makes it, runs under a plain denial.
            unconfined(&own, &["check", "proven", "--tier", "0"]);
            assert!(own.join("home/.una/proof-cache.key").is_file());
        } else {
            assert_eq!(control.status.code(), Some(1), "{control:?}");
        }

        let mut command = without_network(&own, kill, &pinned_una::una_with_runtime());
        command.arg("mcp");
        let mut session = Session::of(command);
        for (tool, arguments, args) in [
            ("version", json!({}), vec!["--version"]),
            (
                "explain",
                json!({ "code": "U0001" }),
                vec!["explain", "U0001"],
            ),
            (
                "check",
                json!({ "path": "proven" }),
                vec!["check", "proven"],
            ),
            (
                "check",
                json!({ "path": "refuted" }),
                vec!["check", "refuted"],
            ),
            (
                "fix",
                json!({ "path": "refuted", "tier": 0 }),
                vec!["fix", "refuted", "--tier", "0", "--dry-run"],
            ),
            (
                "fmt",
                json!({ "path": "proven" }),
                vec!["fmt", "--check", "proven"],
            ),
        ] {
            let response = session.call(tool, arguments);
            let what = format!("{args:?}, kill: {kill}");
            assert_same(&response, &unconfined(&own, &args), &what);
        }
        let (code, stderr) = session.finish();
        assert_eq!(code, Some(0), "kill: {kill}: {stderr}");
    }
}
