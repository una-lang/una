//! Limits on `Http` grants in both engines (ADR 0117 rule 8, IF4, `spec/27 §9`): the same
//! programs, interpreted and native, against a local server, and the start-up checks of a
//! limited `--grant`. No test needs the network. Since `L_lim` takes the precise `τ_conc` of
//! `spec/27 §11` (#1154), a program whose requests run in started tasks beside work on `public`
//! and `internal` data can carry limits, so programs of started requests live here too: five
//! requests of a `tasks` statement sharing a bucket, under `--virtual-time`, where both engines
//! follow the interpreter's schedule and the requests reach the bucket one after another
//! (`spec/27 §8` rule 3), and a full queue, the one case with requests in flight at once, natively
//! on the real clock. A slot
//! held by an interrupted request until its exchange returns, and crossing redirect chains, need
//! requests in flight at once, which the interpreter, running started tasks and the branches of
//! a race one at a time (`spec/27 §1` rule 5), never has: they are the client's tests, in
//! `crates/una-http/tests/limits.rs`.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

#[path = "common/pinned_una.rs"]
mod pinned_una;

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

#[path = "common/history.rs"]
mod history;
#[path = "common/native_build.rs"]
mod native_build;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// Builds the runtime library next to the `una` binary, once.
fn runtime() {
    static BUILT: OnceLock<()> = OnceLock::new();
    BUILT.get_or_init(|| {
        // Set by the nextest setup script (.config/nextest.toml): the library is built, and a second build in each test
        // process would rewrite it under the tests that link it.
        #[allow(clippy::disallowed_methods)]
        let prebuilt = std::env::var_os("UNA_RT_PREBUILT").is_some();
        if prebuilt {
            return;
        }
        let status = Command::new(env!("CARGO"))
            .args(["build", "--quiet", "-p", "una-rt"])
            .current_dir(root())
            .status()
            .unwrap();
        assert!(status.success(), "cargo build -p una-rt failed");
    });
}

fn una(dir: &Path, args: &[&str]) -> Output {
    runtime();
    Command::new(pinned_una::una_with_runtime())
        .env("HOME", env!("CARGO_TARGET_TMPDIR"))
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .output()
        .unwrap()
}

/// A server on `127.0.0.1`: `/hop` redirects to `/ok` on the same origin, `/slow` answers 200
/// after 600 ms, every other path answers 200 at once; it counts the requests it read.
struct Server {
    port: u16,
    seen: Arc<AtomicUsize>,
}

impl Server {
    fn start() -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&seen);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let counted = Arc::clone(&counted);
                std::thread::spawn(move || {
                    let path = read_path(&mut stream);
                    counted.fetch_add(1, Ordering::SeqCst);
                    // `/slow` answers after 600 ms, for the waits of requests in flight.
                    if path == "/slow" {
                        std::thread::sleep(Duration::from_millis(600));
                    }
                    let answer = match path.as_str() {
                        "/hop" => {
                            "HTTP/1.1 302 Found\r\nLocation: /ok\r\nContent-Length: 0\r\n\r\n"
                        }
                        _ => "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok",
                    };
                    let _ = stream.write_all(answer.as_bytes());
                });
            }
        });
        Server { port, seen }
    }

    /// The requests read since the last call.
    fn take(&self) -> usize {
        self.seen.swap(0, Ordering::SeqCst)
    }
}

fn read_path(stream: &mut TcpStream) -> String {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut bytes = Vec::new();
    let mut byte = [0u8; 1];
    while !bytes.ends_with(b"\r\n\r\n") {
        match stream.read(&mut byte) {
            Ok(1) => bytes.push(byte[0]),
            _ => break,
        }
    }
    String::from_utf8_lossy(&bytes)
        .split(' ')
        .nth(1)
        .unwrap_or("")
        .to_owned()
}

/// A package of edition 0.4 named `name`, whose `ita.una` has `grants` under `run grants`, and
/// whose one module `name` is `program`.
fn package(name: &str, grants: &str, program: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("una-limits-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ita.una"),
        format!(
            "ita {name}\n  version 0.1.0\n  edition 0.4\n\nrun\n  entry {name}\n  grants\n{grants}"
        ),
    )
    .unwrap();
    std::fs::copy(
        root().join("tests/conformance/runtime/for_ever_on_stop/ita.lock"),
        dir.join("ita.lock"),
    )
    .unwrap();
    std::fs::write(dir.join(format!("src/{name}.una")), program).unwrap();
    std::fs::create_dir_all(dir.join("out")).unwrap();
    dir
}

/// A function that writes a request's outcome as text, `ok <status>` or the failure's
/// variant: a program writes it to `out/v.txt`, since a run's trace redacts it (S-45, #1552).
const SHOWN: &str = r#"
shown(r: internal Result[internal Response, internal HttpError]) -> internal Text
=
  when r
    is Ok(response) -> "ok {response.status}"
    is Err(e) -> "{e}"
"#;

/// The grant of `out/`, where a program writes the variants of its outcomes.
const OUT: &str = "    files \"out/\" write\n";

/// What the last engine wrote to `out/v.txt`.
fn written(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("out/v.txt")).unwrap_or_default()
}

/// The outcomes of a trace: `op:Variant` for a failure, the outcome's kind otherwise. A
/// request's outcome is `internal`, so a run's trace shows it as `redacted` (S-45, #1552,
/// `spec/11 §5`): these tests see its failures through timing and the `timeout` events only.
fn outcomes(trace: &serde_json::Value) -> Vec<String> {
    trace
        .as_array()
        .unwrap()
        .iter()
        .map(|event| {
            let outcome = &event["outcome"];
            match outcome["variant"].as_str() {
                Some(variant) => format!("{}:{variant}", event["op"].as_str().unwrap_or("")),
                None => outcome["kind"].as_str().unwrap_or("").to_owned(),
            }
        })
        .collect()
}

/// Runs the package in both engines with `flags`, and returns each run's time, its output and
/// its trace, after checking that both exit with 0 and agree.
fn both(dir: &Path, name: &str, flags: &[&str]) -> [(Duration, serde_json::Value); 2] {
    let started = Instant::now();
    let mut args = vec!["--json", "run", "."];
    args.extend(flags);
    let interpreted = una(dir, &args);
    let interpreted_time = started.elapsed();
    assert_eq!(interpreted.status.code(), Some(0), "{interpreted:?}");
    let document: serde_json::Value = serde_json::from_slice(&interpreted.stdout).unwrap();
    assert_eq!(
        document["output"],
        serde_json::json!(["done"]),
        "{document}"
    );
    // What a program wrote to `out/v.txt`, its outcomes' variants, which a run's trace redacts
    // (S-45): the executable must write the same.
    let written = std::fs::read_to_string(dir.join("out/v.txt")).ok();
    let _ = std::fs::remove_file(dir.join("out/v.txt"));

    let built = una(dir, &["build", "."]);
    assert_eq!(built.status.code(), Some(0), "{built:?}");
    let trace_file = dir.join("trace.json");
    // The system checks a new executable at its first launch, which can take seconds on a
    // loaded machine (#2001): launched once first with a flag it refuses, so only the run is
    // timed.
    let refused = Command::new(dir.join(format!("target/una/{name}")))
        .arg("--no-such-flag")
        .current_dir(dir)
        .output()
        .unwrap();
    assert_eq!(refused.status.code(), Some(2), "{refused:?}");
    let started = Instant::now();
    let native = Command::new(dir.join(format!("target/una/{name}")))
        .args(flags)
        .arg("--trace")
        .arg(&trace_file)
        .current_dir(dir)
        .output()
        .unwrap();
    let native_time = started.elapsed();
    assert_eq!(native.status.code(), Some(0), "{native:?}");
    assert_eq!(String::from_utf8_lossy(&native.stdout), "done\n");
    let native_trace: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(trace_file).unwrap()).unwrap();
    assert_eq!(document["trace"], native_trace);
    assert_eq!(std::fs::read_to_string(dir.join("out/v.txt")).ok(), written);
    [
        (interpreted_time, document["trace"].clone()),
        (native_time, native_trace),
    ]
}

#[test]
fn a_bucket_is_shared_through_a_rebinding_in_both_engines() {
    // Two per second, four requests, two through `with @web = @http`: the rebinding shares the
    // instance, so the third waits about half a second and the fourth a second.
    let server = Server::start();
    let port = server.port;
    let program = format!(
        r#"module paced

fetch(url: Text) -> internal Bool
  uses @web: Http[get]
=
  let outcome = attempt @web.get(url, headers: [], key_name: None)
  when outcome
    is Ok(response) -> response.status == 200
    is Err(failure) -> false

pub main() -> Unit
  uses @console: Console[print]
  uses @http: Http[get]
=
  let a = fetch("http://127.0.0.1:{port}/a") with @web = @http
  let b = fetch("http://127.0.0.1:{port}/b") with @web = @http
  let c = attempt @http.get("http://127.0.0.1:{port}/c", headers: [], key_name: None)
  let d = attempt @http.get("http://127.0.0.1:{port}/d", headers: [], key_name: None)
  @console.print("done")
"#
    );
    let dir = package(
        "paced",
        &format!(
            "    console\n    http \"http://127.0.0.1:{port}\" get\n      at most 2 per second\n"
        ),
        &program,
    );
    for (time, trace) in both(&dir, "paced", &[]) {
        assert!(time >= Duration::from_millis(900), "{time:?}");
        assert_eq!(
            outcomes(&trace),
            ["redacted", "redacted", "redacted", "redacted", "ok"],
            "{trace}"
        );
    }
    assert_eq!(server.take(), 8);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_broad_and_a_narrow_grant_are_both_charged_in_both_engines() {
    // The broad grant has no limits; the narrow one allows two per second. Both allow `get` on
    // the origin, so each request is charged to both, and the third waits.
    let server = Server::start();
    let port = server.port;
    let program = format!(
        r#"module narrow

pub main() -> Unit
  uses @console: Console[print]
  uses @http: Http[get]
=
  let a = attempt @http.get("http://127.0.0.1:{port}/a", headers: [], key_name: None)
  let b = attempt @http.get("http://127.0.0.1:{port}/b", headers: [], key_name: None)
  let c = attempt @http.get("http://127.0.0.1:{port}/c", headers: [], key_name: None)
  @console.print("done")
"#
    );
    let dir = package(
        "narrow",
        &format!(
            "    console\n    http \"http://127.0.0.1:{port}\" get, post\n    http \"http://127.0.0.1:{port}\" get\n      at most 2 per second\n"
        ),
        &program,
    );
    for (time, _) in both(&dir, "narrow", &[]) {
        assert!(time >= Duration::from_millis(450), "{time:?}");
    }
    assert_eq!(server.take(), 6);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_redirect_to_the_same_origin_under_one_at_once_completes_in_both_engines() {
    // Each hop releases its slot when its response is read, before the redirect asks for its
    // own (ADR 0117 rule 8, No deadlock, item 1).
    let server = Server::start();
    let port = server.port;
    let program = format!(
        r#"module hops
{SHOWN}
pub main() -> Unit
  uses @console: Console[print]
  uses @files: Files[write]
  uses @http: Http[get]
  fails FileError
=
  let reply = attempt @http.get("http://127.0.0.1:{port}/hop", headers: [], key_name: None)
  @files.write("v.txt", content: shown(reply))
    if error pass
  @console.print("done")
"#
    );
    let dir = package(
        "hops",
        &format!(
            "    console\n{OUT}    http \"http://127.0.0.1:{port}\" get\n      at most 1 at once\n"
        ),
        &program,
    );
    for (time, trace) in both(&dir, "hops", &["--http-timeout", "20"]) {
        assert!(time < Duration::from_secs(15), "{time:?}");
        assert_eq!(outcomes(&trace), ["redacted", "ok", "ok"], "{trace}");
    }
    assert_eq!(written(&dir), "ok 200");
    // Two hops per run.
    assert_eq!(server.take(), 4);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_wait_at_a_limit_is_cut_by_within_in_both_engines() {
    // One request per hour: the second waits at the limit until the `within`'s deadline, and
    // fails with `TimedOut`, never sent (`spec/27 §9` rule 4).
    let server = Server::start();
    let port = server.port;
    let program = format!(
        r#"module cut

import std.time (millisecond)
{SHOWN}
pub main() -> Unit
  uses @console: Console[print]
  uses @files: Files[write]
  uses @http: Http[get]
  fails FileError
=
  let first = attempt @http.get("http://127.0.0.1:{port}/a", headers: [], key_name: None)
  let url = "http://127.0.0.1:{port}/b"
  let second = attempt @http.get(url, headers: [], key_name: None) within 100 * millisecond
  let cut: internal Text = when second
    is Ok(response) -> "ok {{response.status}}"
    is Err(e) -> "{{e}}"
  @files.write("v.txt", content: "{{shown(first)}}|{{cut}}")
    if error pass
  @console.print("done")
"#
    );
    let dir = package(
        "cut",
        &format!(
            "    console\n{OUT}    http \"http://127.0.0.1:{port}\" get\n      at most 1 per hour\n"
        ),
        &program,
    );
    for (time, trace) in both(&dir, "cut", &["--http-timeout", "30"]) {
        assert!(time < Duration::from_secs(15), "{time:?}");
        assert_eq!(
            outcomes(&trace),
            ["redacted", "redacted", "timeout", "ok", "ok"],
            "{trace}"
        );
    }
    assert_eq!(written(&dir), "ok 200|TimedOut");
    assert_eq!(server.take(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The `--http-timeout` of [`the_http_timeout_covers_a_wait_at_a_limit_in_both_engines`], in
/// seconds. It bounds the first request too, whose exchange with the local server must end
/// within it for the second to wait at the limit: 1 second, the old value, left a loaded
/// machine too little for that exchange (#1573). Each engine waits this long once.
const HTTP_TIMEOUT_SECS: u64 = 5;

#[test]
fn the_http_timeout_covers_a_wait_at_a_limit_in_both_engines() {
    // One request per hour: the second waits at the limit until the time-out, and fails with
    // `TimedOut`, never sent (`spec/27 §9` rule 4). Without the time-out it would wait an hour;
    // the run takes the time-out, less a margin for the clocks, and at most 15 seconds more,
    // the bound of the other cases of this file.
    let server = Server::start();
    let port = server.port;
    let program = format!(
        r#"module timed
{SHOWN}
pub main() -> Unit
  uses @console: Console[print]
  uses @files: Files[write]
  uses @http: Http[get]
  fails FileError
=
  let first = attempt @http.get("http://127.0.0.1:{port}/a", headers: [], key_name: None)
  let second = attempt @http.get("http://127.0.0.1:{port}/b", headers: [], key_name: None)
  @files.write("v.txt", content: "{{shown(first)}}|{{shown(second)}}")
    if error pass
  @console.print("done")
"#
    );
    let dir = package(
        "timed",
        &format!(
            "    console\n{OUT}    http \"http://127.0.0.1:{port}\" get\n      at most 1 per hour\n"
        ),
        &program,
    );
    let timeout = Duration::from_secs(HTTP_TIMEOUT_SECS);
    let flag = HTTP_TIMEOUT_SECS.to_string();
    for (time, trace) in both(&dir, "timed", &["--http-timeout", &flag]) {
        assert!(time >= timeout - Duration::from_millis(100), "{time:?}");
        assert!(time < timeout + Duration::from_secs(15), "{time:?}");
        assert_eq!(
            outcomes(&trace),
            ["redacted", "redacted", "ok", "ok"],
            "{trace}"
        );
    }
    assert_eq!(written(&dir), "ok 200|TimedOut");
    assert_eq!(server.take(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn under_virtual_time_refills_move_the_clock_alike_in_both_engines() {
    // ADR 0116 rule 19: a wait for a refill is a wait on time. Two per second, five requests:
    // the clock reads 0, 0, 500, 1000 and 1500 after them in both engines, with the same trace,
    // and the run takes no wall time to wait. The readings follow requests whose answers are
    // `internal`, so they are `internal` (ADR 0116 amendment of 2026-11-09, #898): the program
    // writes them to a file, which a run on `internal` data may do, and prints `done`.
    let server = Server::start();
    let port = server.port;
    let mut body = String::new();
    for k in 1..=5 {
        body.push_str(&format!(
            "  let r{k} = attempt @http.get(\"http://127.0.0.1:{port}/{k}\", headers: [], key_name: None)\n  let t{k} = @clock.now()\n"
        ));
    }
    let program = format!(
        "module refills\n\npub main() -> Unit\n  uses @console: Console[print]\n  uses @clock: Clock[now]\n  uses @files: Files[write]\n  uses @http: Http[get]\n  fails FileError\n=\n{body}  @files.write(\"v.txt\", content: \"{{t1}} {{t2}} {{t3}} {{t4}} {{t5}}\")\n    if error pass\n  @console.print(\"done\")\n"
    );
    let dir = package(
        "refills",
        &format!(
            "    console\n    clock\n{OUT}    http \"http://127.0.0.1:{port}\" get\n      at most 2 per second\n"
        ),
        &program,
    );
    let readings = "0 0 500 1000 1500";
    // The run checks the package first: its time is what the run may take beyond the check.
    let started = Instant::now();
    let checked = una(&dir, &["check", "."]);
    assert_eq!(checked.status.code(), Some(0), "{checked:?}");
    let check_time = started.elapsed();
    let started = Instant::now();
    let interpreted = una(&dir, &["--json", "run", ".", "--virtual-time"]);
    let interpreted_time = started.elapsed();
    assert_eq!(interpreted.status.code(), Some(0), "{interpreted:?}");
    let document: serde_json::Value = serde_json::from_slice(&interpreted.stdout).unwrap();
    assert_eq!(
        document["output"],
        serde_json::json!(["done"]),
        "{document}"
    );
    assert_eq!(written(&dir), readings);
    let _ = std::fs::remove_file(dir.join("out/v.txt"));
    let built = una(&dir, &["build", "."]);
    assert_eq!(built.status.code(), Some(0), "{built:?}");
    let trace_file = dir.join("trace.json");
    // The system checks a new executable at its first launch, which can take a second or more
    // on a loaded machine: launched once first with a flag it refuses, so only the run is timed.
    let _ = Command::new(dir.join("target/una/refills"))
        .arg("--no-such-flag")
        .current_dir(&dir)
        .output()
        .unwrap();
    let native_started = Instant::now();
    let native = Command::new(dir.join("target/una/refills"))
        .args(["--virtual-time", "--trace"])
        .arg(&trace_file)
        .current_dir(&dir)
        .output()
        .unwrap();
    let native_time = native_started.elapsed();
    assert_eq!(native.status.code(), Some(0), "{native:?}");
    assert_eq!(String::from_utf8_lossy(&native.stdout), "done\n");
    assert_eq!(written(&dir), readings);
    let native_trace: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(trace_file).unwrap()).unwrap();
    assert_eq!(document["trace"], native_trace);
    // A second and a half of waits, in no wall time.
    assert!(native_time < Duration::from_millis(1000), "{native_time:?}");
    assert!(
        interpreted_time < check_time + Duration::from_millis(1000),
        "{interpreted_time:?} after a check of {check_time:?}"
    );
    assert_eq!(server.take(), 10);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_history_of_a_limit_does_not_depend_on_a_secret() {
    // A two-run differential (ADR 0116, slice T1, issue #1147): the same program twice,
    // changing only the `secret` `key`, under the real clock, with one request per second given
    // at start-up; what the outside sees, the exit status, the output and the requests the
    // server receives, must be the same in both runs, in each engine. Before the fix, `L_lim`
    // covered only `fetch`, whose timing is `internal`, so both runs started, and the server
    // received 1 request when `key` was 0 and 2 when it was large, as the positive control of
    // `timing_channels.rs` shows of the `public` twin. Now `run`, an ancestor of the request,
    // makes `L_lim` `secret`, and both runs are refused before `main`, exit code 2, the same way,
    // which is deterministic: this half runs in the ordinary suite.
    let server = history::CountingServer::start();
    for native in [false, true] {
        let large = history::large_key(native);
        let secret = [
            history::observe_history(&server, 0, true, native),
            history::observe_history(&server, large, true, native),
        ];
        assert_eq!(secret[0], secret[1], "native {native}: {secret:?}");
        assert_eq!(secret[0], (Some(2), String::new(), 0), "native {native}");
    }
}

#[test]
fn a_request_called_from_a_lambda_names_the_code_between_requests() {
    // The conformance case `limits_between_lambda_secret` (ADR 0116 P1, P8, P11): the requests
    // in `fetch` are called only from a lambda, which runs `twice`, whose code between its two
    // requests works on a captured `secret`, so U4001 names the code between requests of a function
    // that leads to it (`run`, whose call of `serve` runs `twice`). Its
    // twin `limits_lambda_handler`, with no such work, is accepted.
    for (name, refused) in [
        ("limits_between_lambda_secret", true),
        ("limits_lambda_handler", false),
    ] {
        let case = root().join("tests/conformance/security").join(name);
        let dir = std::env::temp_dir().join(format!("una-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        for file in ["ita.una", "ita.lock", "src/relay.una"] {
            std::fs::copy(case.join(file), dir.join(file)).unwrap();
        }
        let checked = una(&dir, &["check", "."]);
        let stderr = String::from_utf8_lossy(&checked.stderr);
        if refused {
            assert_eq!(checked.status.code(), Some(1), "{checked:?}");
            assert!(stderr.contains("U4001"), "{stderr}");
            assert!(
                stderr.contains("depends on the code between two requests in `relay."),
                "{stderr}"
            );
        } else {
            assert_eq!(checked.status.code(), Some(0), "{checked:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A program whose request is made after work on a `secret` parameter when `secretly`, so its
/// `L_lim` is `secret`; `internal` otherwise.
fn startup_program(port: u16, secretly: bool) -> String {
    let (param, work) = if secretly {
        (", key: secret Int", "  let doubled = key * 2\n")
    } else {
        ("", "")
    };
    let argument = if secretly { ", key: 7" } else { "" };
    format!(
        r#"module startup

fetch(url: Text{param}) -> Unit
  uses @http: Http[get]
=
{work}  let outcome = attempt @http.get(url, headers: [], key_name: None)
  unit

pub main() -> Unit
  uses @http: Http[get]
=
  fetch("http://127.0.0.1:{port}/a"{argument})
"#
    )
}

#[test]
fn a_limited_grant_flag_is_refused_before_main_when_l_lim_is_secret() {
    // ADR 0117 IF4: checked without limits, the program starts; given limits by `--grant`, it
    // is refused before `main` (exit code 2) when `L_lim` is `secret`, and starts when it is
    // `internal`, in `una run` and in the executable alike.
    let server = Server::start();
    let port = server.port;
    let limited = format!("http:http://127.0.0.1:{port}:get;1/once");
    let grants = format!("    http \"http://127.0.0.1:{port}\" get\n");
    for (secretly, code) in [(true, 2), (false, 0)] {
        let dir = package("startup", &grants, &startup_program(port, secretly));
        let checked = una(&dir, &["check", "."]);
        assert_eq!(checked.status.code(), Some(0), "{checked:?}");
        let plain = una(&dir, &["run", "."]);
        assert_eq!(plain.status.code(), Some(0), "{plain:?}");
        let run = una(&dir, &["run", ".", "--grant", &limited]);
        assert_eq!(run.status.code(), Some(code), "{run:?}");
        let built = una(&dir, &["build", "."]);
        assert_eq!(built.status.code(), Some(0), "{built:?}");
        let executable = dir.join("target/una/startup");
        let native = Command::new(&executable)
            .args(["--grant", &limited])
            .current_dir(&dir)
            .output()
            .unwrap();
        assert_eq!(native.status.code(), Some(code), "{native:?}");
        if secretly {
            for output in [&run, &native] {
                let stderr = String::from_utf8_lossy(&output.stderr);
                assert!(
                    stderr.contains(&format!("the grant `{limited}` has limits, but this program's requests are timed by `")),
                    "{stderr}"
                );
            }
            // Without the flag, the executable starts.
            let unlimited = Command::new(&executable)
                .current_dir(&dir)
                .output()
                .unwrap();
            assert_eq!(unlimited.status.code(), Some(0), "{unlimited:?}");
            // `una check` reports U4001 at the request once `run grants` carry limits.
            std::fs::write(
                dir.join("ita.una"),
                format!(
                    "ita startup\n  version 0.1.0\n  edition 0.4\n\nrun\n  entry startup\n  grants\n{grants}      at most 1 at once\n"
                ),
            )
            .unwrap();
            let limits = una(&dir, &["check", "."]);
            assert_eq!(limits.status.code(), Some(1), "{limits:?}");
            assert!(
                String::from_utf8_lossy(&limits.stderr).contains("U4001"),
                "{limits:?}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The cycle of #2622: `bounce`, a handler of `Getter` that is never installed, performs
/// `Pair.both`, whose handler `twice` performs `Getter.go` twice with work on its seed between
/// the calls, so P11's call graph has a cycle through both capabilities; `web`, which serves
/// `Getter.go` and calls `get_it`, the function that makes the request, lies outside it. The
/// seed is `secret` when `secretly`, and a `public` `Int` otherwise.
fn cycle_program(port: u16, secretly: bool) -> String {
    let ty = if secretly { "secret Int" } else { "Int" };
    format!(
        r#"module relay

capability Getter
  op go(path: Text) -> Unit

capability Pair
  op both(path: Text) -> Unit

seed() -> {ty} = 7

weigh(n: {ty}) -> {ty} = n * 3

get_it(path: Text) -> Unit
  uses @http: Http[get]
=
  let outcome = attempt @http.get(url: "http://127.0.0.1:{port}/{{path}}", headers: [], key_name: None)
  unit

handler web() for Getter
  uses @http: Http[get]
  op go(path) = get_it(path)

handler twice(seed: {ty}) for Pair
  uses @g: Getter[go]
  op both(path) =
    let first = @g.go(path)
    let spent = weigh(seed)
    @g.go(path)

handler bounce() for Getter
  uses @p: Pair[both]
  op go(path) = @p.both(path)

run_pair(path: Text) -> Unit
  uses @p: Pair[both]
=
  @p.both(path)

paired(path: Text) -> Unit
  uses @g: Getter[go]
=
  run_pair(path) with @p = twice(seed: seed())

pub main() -> Unit
  uses @http: Http[get]
=
  paired("a") with @g = web()
"#
    )
}

#[test]
fn a_limited_grant_flag_is_refused_when_a_cycle_of_handlers_works_on_a_secret() {
    // #2622 (lane S): P11 summarized a cycle of handlers' operations from the bodies inside the
    // cycle only, so the request that `web`, outside it, leads to was not seen, and the `secret`
    // work between two requests in `twice` did not count; the meet with P10 took that too-low
    // label, and a limited `--grant` was accepted, so the limit's schedule followed the
    // `secret` (review 1 of #2621). Now the run and the executable are refused before `main`
    // (exit code 2), with no request sent; the `public` twin starts and makes both requests.
    let server = Server::start();
    let port = server.port;
    let limited = format!("http:http://127.0.0.1:{port}:get;1/once");
    let grants = format!("    http \"http://127.0.0.1:{port}\" get\n");
    for (secretly, code) in [(true, 2), (false, 0)] {
        let dir = package("relay", &grants, &cycle_program(port, secretly));
        let checked = una(&dir, &["check", "."]);
        assert_eq!(checked.status.code(), Some(0), "{checked:?}");
        server.take();
        let run = una(&dir, &["run", ".", "--grant", &limited]);
        assert_eq!(run.status.code(), Some(code), "{run:?}");
        assert_eq!(server.take(), if secretly { 0 } else { 2 }, "{run:?}");
        let built = una(&dir, &["build", "."]);
        assert_eq!(built.status.code(), Some(0), "{built:?}");
        let native = Command::new(dir.join("target/una/relay"))
            .args(["--grant", &limited])
            .current_dir(&dir)
            .output()
            .unwrap();
        assert_eq!(native.status.code(), Some(code), "{native:?}");
        assert_eq!(server.take(), if secretly { 0 } else { 2 }, "{native:?}");
        if secretly {
            for output in [&run, &native] {
                let stderr = String::from_utf8_lossy(&output.stderr);
                assert!(
                    stderr.contains(&format!(
                        "the grant `{limited}` has limits, but this program's requests are timed by `secret` data"
                    )),
                    "{stderr}"
                );
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A program whose request is in the operation of a handler that `main` installs, after work on
/// a `secret` key in `main` when `secretly`, so its `L_lim` is `secret`; `public` otherwise
/// (#2541).
fn handler_program(port: u16, secretly: bool) -> String {
    let work = if secretly {
        "  let doubled = weigh(7)\n"
    } else {
        ""
    };
    format!(
        r#"module handlerop

capability Getter
  op go(path: Text) -> Unit

handler web() for Getter
  uses @http: Http[get]
  op go(path) =
    let outcome = attempt @http.get(url: "http://127.0.0.1:{port}/{{path}}", headers: [],
      key_name: None
    )
    unit

weigh(key: secret Int) -> secret Int = key * 3

fetch_twice(path: Text) -> Unit
  uses @g: Getter[go]
=
  let first = @g.go(path)
  @g.go(path)

pub main() -> Unit
  uses @http: Http[get]
=
  let first = fetch_twice("a") with @g = web()
{work}  fetch_twice("b") with @g = web()
"#
    )
}

#[test]
fn a_limited_grant_flag_takes_a_request_in_a_handler_operation() {
    // `spec/27 §9` rule 5 (#2541): a request in a handler's operation is labeled by the
    // ancestors of the handler's node, the function that installs it and those that perform its
    // operation, not by the top label. On `public` work, `una run` and the executable start with
    // a limited `--grant`, and both make the four requests; with work on a `secret` key between
    // the installations they are refused before `main` (exit code 2), the same way.
    let server = Server::start();
    let port = server.port;
    let limited = format!("http:http://127.0.0.1:{port}:get;1/once");
    let grants = format!("    http \"http://127.0.0.1:{port}\" get\n");
    for (secretly, code) in [(false, 0), (true, 2)] {
        let dir = package("handlerop", &grants, &handler_program(port, secretly));
        let checked = una(&dir, &["check", "."]);
        assert_eq!(checked.status.code(), Some(0), "{checked:?}");
        server.take();
        let run = una(&dir, &["run", ".", "--grant", &limited]);
        assert_eq!(run.status.code(), Some(code), "{run:?}");
        assert_eq!(server.take(), if secretly { 0 } else { 4 }, "{run:?}");
        let built = una(&dir, &["build", "."]);
        assert_eq!(built.status.code(), Some(0), "{built:?}");
        let native = Command::new(dir.join("target/una/handlerop"))
            .args(["--grant", &limited])
            .current_dir(&dir)
            .output()
            .unwrap();
        assert_eq!(native.status.code(), Some(code), "{native:?}");
        assert_eq!(server.take(), if secretly { 0 } else { 4 }, "{native:?}");
        if secretly {
            for output in [&run, &native] {
                let stderr = String::from_utf8_lossy(&output.stderr);
                assert!(
                    stderr.contains(&format!(
                        "the grant `{limited}` has limits, but this program's requests are timed by `"
                    )),
                    "{stderr}"
                );
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn the_orders_example_takes_limits_on_its_http_grant() {
    // #2541: `examples/orders` makes its requests in the operations of the handler
    // `document_store`, which `handle` installs, on `internal` data. With limits on its `http`
    // grant, `una check` accepts it: before #2541 a request in a handler's operation was labeled
    // by the top label, and both requests were U4001.
    let example = root().join("examples/orders");
    let dir = std::env::temp_dir().join(format!("una-limits-orders-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    for file in ["ita.lock", "src/api.una", "src/store.una"] {
        std::fs::copy(example.join(file), dir.join(file)).unwrap();
    }
    let manifest = std::fs::read_to_string(example.join("ita.una")).unwrap();
    let grant = "    http \"http://127.0.0.1:5984\" get, put\n";
    assert!(manifest.contains(grant), "{manifest}");
    std::fs::write(
        dir.join("ita.una"),
        manifest.replace(grant, &format!("{grant}      at most 100 per second\n")),
    )
    .unwrap();
    let checked = una(&dir, &["check", "."]);
    assert_eq!(checked.status.code(), Some(0), "{checked:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_proxy_example_takes_limits_on_its_http_grant() {
    // #2542: `examples/proxy` makes its request in a started task, whose code filters the
    // request's headers with a lambda written at the call of `filter`. The lambda counts by
    // what it captures and runs (`spec/27 §11` rule 3), all `internal`, so with limits on its
    // `http` grant `una check` accepts it: before #2542 the prelude call made the task's work
    // top-labeled, and the request was U4001 ("tasks that can run beside a request").
    let example = root().join("examples/proxy");
    let dir = std::env::temp_dir().join(format!("una-limits-proxy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    for file in ["ita.lock", "src/proxy.una"] {
        std::fs::copy(example.join(file), dir.join(file)).unwrap();
    }
    let source = std::fs::read_to_string(example.join("src/proxy.una")).unwrap();
    assert!(source.contains(".filter(keep: fn(h)"), "{source}");
    let manifest = std::fs::read_to_string(example.join("ita.una")).unwrap();
    let grant = "    http \"https://upstream.example\" get\n";
    assert!(manifest.contains(grant), "{manifest}");
    std::fs::write(
        dir.join("ita.una"),
        manifest.replace(grant, &format!("{grant}      at most 100 per minute\n")),
    )
    .unwrap();
    let checked = una(&dir, &["check", "."]);
    assert_eq!(checked.status.code(), Some(0), "{checked:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_limited_grant_flag_needs_edition_0_4() {
    // `RateLimited` exists in edition 0.4 only, so a package of an earlier edition takes no
    // limits (`spec/27 §9` rule 1), and an invalid limit is no grant: usage errors.
    let dir = std::env::temp_dir().join(format!("una-limits-early-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("una.toml"),
        "[package]\nname = \"early\"\nversion = \"0.1.0\"\nedition = \"0.3\"\n\n[run]\nentry = \"early\"\n",
    )
    .unwrap();
    std::fs::copy(
        root().join("verification.lock"),
        dir.join("verification.lock"),
    )
    .unwrap();
    std::fs::write(
        dir.join("src/early.una"),
        "module early\n\npub main() -> Unit\n  uses @http: Http[get]\n=\n  let r = attempt @http.get(\"http://127.0.0.1:1/\", headers: [], key_name: None)\n  unit\n",
    )
    .unwrap();
    let plain = una(&dir, &["run", ".", "--grant", "http:http://127.0.0.1:1"]);
    assert_eq!(plain.status.code(), Some(0), "{plain:?}");
    for grant in [
        "http:http://127.0.0.1:1;1/once",
        "http:http://127.0.0.1:1;0/once",
        "http:http://127.0.0.1:1;1/once;2/once",
        "http:http://127.0.0.1:1;1/fortnight",
    ] {
        let run = una(&dir, &["run", ".", "--grant", grant]);
        assert_eq!(run.status.code(), Some(2), "{grant}: {run:?}");
    }
    // The executable of an earlier edition embeds no `L_lim`, and refuses limits too.
    let built = una(&dir, &["build", "."]);
    assert_eq!(built.status.code(), Some(0), "{built:?}");
    let native = Command::new(dir.join("target/una/early"))
        .args(["--grant", "http:http://127.0.0.1:1;1/once"])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert_eq!(native.status.code(), Some(2), "{native:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Runs the package interpreted and natively with `flags`, both expected to exit with 0, and
/// returns each engine's printed lines; under the virtual clock, the two traces must be equal
/// too (on the real clock, `Clock.now` reads differ). `between` runs after the interpreter, before
/// the build, to collect what it wrote.
fn lines_in_both(
    dir: &Path,
    name: &str,
    flags: &[&str],
    between: impl FnOnce(),
) -> [Vec<String>; 2] {
    let mut args = vec!["--json", "run", "."];
    args.extend(flags);
    let interpreted = una(dir, &args);
    assert_eq!(interpreted.status.code(), Some(0), "{interpreted:?}");
    let document: serde_json::Value = serde_json::from_slice(&interpreted.stdout).unwrap();
    let interpreted_lines: Vec<String> = document["output"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| line.as_str().unwrap().to_owned())
        .collect();
    between();
    let built = una(dir, &["build", "."]);
    assert_eq!(built.status.code(), Some(0), "{built:?}");
    let trace_file = dir.join("trace.json");
    let native = Command::new(dir.join(format!("target/una/{name}")))
        .args(flags)
        .arg("--trace")
        .arg(&trace_file)
        .current_dir(dir)
        .output()
        .unwrap();
    assert_eq!(native.status.code(), Some(0), "{native:?}");
    let native_trace: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(trace_file).unwrap()).unwrap();
    if flags.contains(&"--virtual-time") {
        assert_eq!(document["trace"], native_trace);
    }
    let native_lines = String::from_utf8_lossy(&native.stdout)
        .lines()
        .map(str::to_owned)
        .collect();
    [interpreted_lines, native_lines]
}

#[test]
fn five_requests_of_a_tasks_statement_share_a_bucket_alike_in_both_engines() {
    // #1154: two per second, five started tasks, each reading the clock after its request.
    // Under `--virtual-time` the readings are 0, 0, 500, 1000 and 1500 in both engines, with
    // the same trace: the bucket serves the tasks in the order they reached it. Each reading
    // follows a request whose answer is `internal`, so it is `internal` (ADR 0116 amendment of
    // 2026-11-09, #898): each task writes it to its own file, and the run prints `done`.
    let server = Server::start();
    let port = server.port;
    let mut starts = String::new();
    for k in 1..=5 {
        starts.push_str(&format!(
            "    start fetch(\"http://127.0.0.1:{port}/{k}\", path: \"t{k}.txt\")\n"
        ));
    }
    let program = format!(
        "module inflight\n\nfetch(url: Text, path: Text) -> Unit\n  uses @clock: Clock[now]\n  uses @files: Files[write]\n  uses @http: Http[get]\n=\n  let reply = attempt @http.get(url, headers: [], key_name: None)\n  let t = @clock.now()\n  let written = attempt @files.write(path, content: \"{{t}}\")\n  unit\n\npub main() -> Unit\n  uses @console: Console[print]\n  uses @clock: Clock[now]\n  uses @files: Files[write]\n  uses @http: Http[get]\n=\n  tasks\n{starts}  @console.print(\"done\")\n"
    );
    let dir = package(
        "inflight",
        &format!(
            "    console\n    clock\n{OUT}    http \"http://127.0.0.1:{port}\" get\n      at most 2 per second\n"
        ),
        &program,
    );
    let checked = una(&dir, &["check", "."]);
    assert_eq!(checked.status.code(), Some(0), "{checked:?}");
    // The readings the tasks wrote, by task, and the files removed for the next engine.
    let readings = |dir: &Path| -> Vec<String> {
        (1..=5)
            .map(|k| {
                let path = dir.join(format!("out/t{k}.txt"));
                let found = std::fs::read_to_string(&path).unwrap_or_default();
                let _ = std::fs::remove_file(&path);
                found
            })
            .collect()
    };
    let mut written = Vec::new();
    let [interpreted, native] = lines_in_both(&dir, "inflight", &["--virtual-time"], || {
        written.push(readings(&dir));
    });
    written.push(readings(&dir));
    assert_eq!(interpreted, ["done"]);
    assert_eq!(native, ["done"]);
    assert_eq!(written[0], written[1]);
    let mut sorted: Vec<u64> = written[0].iter().map(|t| t.parse().unwrap()).collect();
    sorted.sort_unstable();
    assert_eq!(sorted, [0, 0, 500, 1000, 1500]);
    assert_eq!(server.take(), 10);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_full_queue_gives_rate_limited_natively_and_waits_in_turn_interpreted() {
    // #1154: one request at once, one waiting, three started tasks against a server that
    // answers after 600 ms. Natively they run at once: one request runs, one waits, and the third
    // finds the queue full and fails with `RateLimited` at once. Each task writes its outcome's
    // variant to its own file, since a run's trace redacts it (S-45).
    let server = Server::start();
    let port = server.port;
    let mut starts = String::new();
    for k in 1..=3 {
        starts.push_str(&format!(
            "    start fetch(\"http://127.0.0.1:{port}/slow\", path: \"v{k}.txt\")\n"
        ));
    }
    let program = format!(
        "module queued\n{SHOWN}\nfetch(url: Text, path: Text) -> Unit\n  uses @files: Files[write]\n  uses @http: Http[get]\n=\n  let reply = attempt @http.get(url, headers: [], key_name: None)\n  let written = attempt @files.write(path, content: shown(reply))\n  unit\n\npub main() -> Unit\n  uses @console: Console[print]\n  uses @files: Files[write]\n  uses @http: Http[get]\n=\n  tasks\n{starts}  @console.print(\"done\")\n"
    );
    let dir = package(
        "queued",
        &format!(
            "    console\n{OUT}    http \"http://127.0.0.1:{port}\" get\n      at most 1 at once\n      waiting at most 1\n"
        ),
        &program,
    );
    let checked = una(&dir, &["check", "."]);
    assert_eq!(checked.status.code(), Some(0), "{checked:?}");
    let outcomes = |dir: &Path| -> Vec<String> {
        let mut found: Vec<String> = (1..=3)
            .map(|k| std::fs::read_to_string(dir.join(format!("out/v{k}.txt"))).unwrap_or_default())
            .collect();
        found.sort();
        for k in 1..=3 {
            let _ = std::fs::remove_file(dir.join(format!("out/v{k}.txt")));
        }
        found
    };
    let interpreted = una(&dir, &["--json", "run", "."]);
    assert_eq!(interpreted.status.code(), Some(0), "{interpreted:?}");
    let interpreted = outcomes(&dir);
    let built = una(&dir, &["build", "."]);
    assert_eq!(built.status.code(), Some(0), "{built:?}");
    let native = Command::new(dir.join("target/una/queued"))
        .current_dir(&dir)
        .output()
        .unwrap();
    assert_eq!(native.status.code(), Some(0), "{native:?}");
    let native = outcomes(&dir);
    // The interpreter runs started tasks one at a time (`spec/27 §1` rule 5), the sequential
    // schedule of `spec/19 §8` rule 1 and `spec/27 §8` rule 2: its requests never wait together,
    // and all three are served.
    assert_eq!(interpreted, ["ok 200", "ok 200", "ok 200"]);
    // The executable runs them at once: one in flight, one waiting, the third refused at once,
    // never sent.
    assert_eq!(native, ["RateLimited", "ok 200", "ok 200"]);
    assert_eq!(server.take(), 5);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A program with a loop between two requests, which runs as many times as a constant says:
/// `secret` when `secretly`, `public` otherwise. The body does not read `i`, whose type has the
/// label of the bound: work on `i` would count that label whatever the constant's own did.
fn constant_program(port: u16, secretly: bool) -> String {
    let label = if secretly { "secret " } else { "" };
    format!(
        r#"module constloop

const rounds: {label}Int = 3

ask(path: Text) -> Unit
  uses @http: Http[get]
=
  const reply = attempt @http.get("http://127.0.0.1:{port}/{{path}}", headers: [], key_name: None)
  unit

work(n: Int) -> Int
=
  for i in 0..<rounds
    const step = n * 2
    unit
  n

pub main() -> Unit
  uses @http: Http[get]
=
  ask("a")
  const spent = work(2)
  ask("b")
"#
    )
}

#[test]
fn a_limited_grant_flag_counts_the_label_of_a_constant_between_two_requests() {
    // `spec/27 §9` rule 5: the package has no limits, so the check accepts it, and the run and
    // the executable refuse a limited `--grant` before `main` (exit code 2), with no request
    // sent, as with a function in place of the constant. The `public` twin makes both requests.
    let server = Server::start();
    let port = server.port;
    let limited = format!("http:http://127.0.0.1:{port}:get;2/once");
    let grants = format!("    http \"http://127.0.0.1:{port}\" get\n");
    for (secretly, code) in [(true, 2), (false, 0)] {
        let dir = package("constloop", &grants, &constant_program(port, secretly));
        // A module constant needs edition 0.5.
        let manifest = std::fs::read_to_string(dir.join("ita.una")).unwrap();
        std::fs::write(
            dir.join("ita.una"),
            manifest.replace("edition 0.4", "edition 0.5"),
        )
        .unwrap();
        let checked = una(&dir, &["check", "."]);
        assert_eq!(checked.status.code(), Some(0), "{checked:?}");
        server.take();
        let run = una(&dir, &["run", ".", "--grant", &limited]);
        assert_eq!(run.status.code(), Some(code), "{run:?}");
        assert_eq!(server.take(), if secretly { 0 } else { 2 }, "{run:?}");
        let built = una(&dir, &["build", "."]);
        assert_eq!(built.status.code(), Some(0), "{built:?}");
        let native = Command::new(dir.join("target/una/constloop"))
            .args(["--grant", &limited])
            .current_dir(&dir)
            .output()
            .unwrap();
        assert_eq!(native.status.code(), Some(code), "{native:?}");
        assert_eq!(server.take(), if secretly { 0 } else { 2 }, "{native:?}");
        if secretly {
            for output in [&run, &native] {
                let stderr = String::from_utf8_lossy(&output.stderr);
                assert!(
                    stderr.contains(&format!(
                        "the grant `{limited}` has limits, but this program's requests are timed by `secret` data"
                    )),
                    "{stderr}"
                );
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
