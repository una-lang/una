//! Runs of programs that serve over live sockets on the real clock, in both engines (ADR 0123
//! rules 1, 4.5, 17 and 18, S4 amendment B.2, `spec/31 §1` and §6): the serve threads start
//! before `main` and accept from the first server operation, a `next` under a deadline is
//! refused by the checks (#2866), a host stop refuses what was not delivered and drains what was, and the hard
//! stop answers every reply right still held with `503` and `Retry-After: 1`, in the
//! interpreter as in native code. An answer of the host to a right its task still held appends no
//! event to the trace.
//!
//! `una run` runs a program that serves, and `una build` builds one, with no test flag (`spec/31
//! §1` rule 10). Both the interpreter of the plain `una run` and the executable link the plain
//! runtime, whose live engine these runs exercise. Each run is bounded, and a run that hangs fails its test.
#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

#[path = "common/native_build.rs"]
mod native_build;
#[path = "common/pinned_una.rs"]
mod pinned_una;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use serde_json::Value;

use native_build::{hooked_una, root, runtime};

/// The longest a run may last before the test fails it as hung.
const HANG: Duration = Duration::from_secs(60);

/// The two engines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Engine {
    Interpreter,
    Native,
}

const ENGINES: [Engine; 2] = [Engine::Interpreter, Engine::Native];

/// A port on `127.0.0.1` that nothing listens on now.
fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

/// A package of edition `0.4` named `name`, granted `console` and `serve` on `port`, whose entry
/// module `srv` is `program`, in a fresh temporary directory; built natively for `engine`.
fn package(name: &str, port: u16, program: &str, engine: Engine) -> PathBuf {
    package_with(name, port, program, engine, false)
}

/// [`package`], whose `ita.una` has, when `served`, a `serve` section that names `srv` in
/// place of the `run entry`.
fn package_with(name: &str, port: u16, program: &str, engine: Engine, served: bool) -> PathBuf {
    let grants = format!("    serve \"http://127.0.0.1:{port}\"\n");
    package_granted(name, &grants, program, engine, served)
}

/// [`package_with`], whose `grants` are `console` and the lines `grants`, each indented by four
/// spaces and ending with a newline.
fn package_granted(
    name: &str,
    grants: &str,
    program: &str,
    engine: Engine,
    served: bool,
) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "una-serve-live-{name}-{engine:?}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ita.una"),
        if served {
            format!(
                "ita {name}\n  version 0.1.0\n  edition 0.4\n\nrun\n  grants\n    console\n{grants}\nserve\n  module srv\n"
            )
        } else {
            format!(
                "ita {name}\n  version 0.1.0\n  edition 0.4\n\nrun\n  entry srv\n  grants\n    console\n{grants}"
            )
        },
    )
    .unwrap();
    std::fs::copy(
        root().join("tests/serve_runs/language_form/ita.lock"),
        dir.join("ita.lock"),
    )
    .unwrap();
    std::fs::write(dir.join("src/srv.una"), program).unwrap();
    if engine == Engine::Native {
        runtime();
        let built = Command::new(pinned_una::una_with_runtime())
            .env("HOME", env!("CARGO_TARGET_TMPDIR"))
            .env("NO_COLOR", "1")
            .args(["build", "."])
            .current_dir(&dir)
            .output()
            .unwrap();
        assert_eq!(built.status.code(), Some(0), "{name}: {built:?}");
    }
    dir
}

/// A run in progress: the child, and the lines of its standard output as they come.
struct Running {
    child: Child,
    lines: Receiver<String>,
    seen: Vec<String>,
    what: String,
}

impl Running {
    /// Waits for the run to print `line`, at most [`HANG`].
    fn expect(&mut self, line: &str) {
        let end = Instant::now() + HANG;
        while !self.seen.iter().any(|seen| seen == line) {
            let left = end.saturating_duration_since(Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(next) => self.seen.push(next),
                Err(why) => {
                    let _ = self.child.kill();
                    // `Disconnected`: the run closed its output; `Timeout`: it said nothing.
                    panic!(
                        "{}: the run never printed `{line}` ({why:?}): {:?}",
                        self.what, self.seen
                    );
                }
            }
        }
    }

    /// Waits for the run to print `line` `count` times, at most [`HANG`].
    fn expect_times(&mut self, line: &str, count: usize) {
        let end = Instant::now() + HANG;
        while self.seen.iter().filter(|seen| *seen == line).count() < count {
            let left = end.saturating_duration_since(Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(next) => self.seen.push(next),
                Err(_) => {
                    let _ = self.child.kill();
                    panic!(
                        "{}: the run never printed `{line}` {count} times: {:?}",
                        self.what, self.seen
                    );
                }
            }
        }
    }

    /// Collects the lines the run prints for `wait`.
    fn collect_for(&mut self, wait: Duration) {
        let end = Instant::now() + wait;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            if let Ok(next) = self.lines.recv_timeout(left) {
                self.seen.push(next);
            }
        }
    }

    /// Sends the process SIGTERM, a host stop request (ADR 0116 rule 14).
    fn terminate(&self) {
        let status = Command::new("kill")
            .args(["-TERM", &self.child.id().to_string()])
            .status()
            .unwrap();
        assert!(status.success());
    }

    /// Waits for the run to end, at most [`HANG`]: its exit code, its standard output and its
    /// standard error.
    fn end(mut self) -> (Option<i32>, Vec<String>, String) {
        let started = Instant::now();
        while self.child.try_wait().unwrap().is_none() {
            if started.elapsed() > HANG {
                let _ = self.child.kill();
                panic!("{}: the run did not end", self.what);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let status = self.child.wait().unwrap();
        while let Ok(line) = self.lines.recv_timeout(Duration::from_secs(5)) {
            self.seen.push(line);
        }
        let mut stderr = String::new();
        if let Some(mut pipe) = self.child.stderr.take() {
            let _ = pipe.read_to_string(&mut stderr);
        }
        (status.code(), std::mem::take(&mut self.seen), stderr)
    }
}

/// A test that fails leaves no server behind.
impl Drop for Running {
    fn drop(&mut self) {
        // Neither call reaches a process that has already been waited for.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Starts the run of the package in `dir`, named `name`, in `engine`, with `args`, writing its
/// trace to `trace.json`.
fn start(dir: &Path, name: &str, engine: Engine, args: &[&str]) -> Running {
    start_with(dir, name, engine, args, &[])
}

/// [`start`], with the environment variables `env` set.
fn start_with(
    dir: &Path,
    name: &str,
    engine: Engine,
    args: &[&str],
    env: &[(&str, &str)],
) -> Running {
    let mut command = match engine {
        Engine::Interpreter => {
            let mut command = Command::new(pinned_una::una_with_runtime());
            command
                .env("HOME", env!("CARGO_TARGET_TMPDIR"))
                .env_remove("UNA_TEST_RUN_SERVER")
                .args(["run", "."]);
            command
        }
        Engine::Native => Command::new(dir.join("target/una").join(name)),
    };
    command.envs(env.iter().copied());
    let mut child = command
        .env("NO_COLOR", "1")
        .args(args)
        .arg("--trace")
        .arg(dir.join("trace.json"))
        .current_dir(dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let (sender, lines) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if sender.send(line).is_err() {
                break;
            }
        }
    });
    Running {
        child,
        lines,
        seen: Vec::new(),
        what: format!("{name} ({engine:?})"),
    }
}

/// A connection to `port`, once the run's listener is bound: the kernel accepts it into the
/// listener's backlog even before the run's first server operation.
fn connect(port: u16) -> TcpStream {
    let started = Instant::now();
    loop {
        match TcpStream::connect(("127.0.0.1", port)) {
            Ok(stream) => {
                stream
                    .set_read_timeout(Some(Duration::from_secs(30)))
                    .unwrap();
                return stream;
            }
            Err(_) if started.elapsed() < Duration::from_secs(30) => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => panic!("cannot connect to port {port}: {error}"),
        }
    }
}

/// Reads one reply of the host from `stream`: its head and its body of `Content-Length` bytes.
fn read_reply(stream: &mut TcpStream) -> String {
    let mut bytes = Vec::new();
    let mut byte = [0u8; 1];
    while !bytes.ends_with(b"\r\n\r\n") {
        match stream.read(&mut byte) {
            Ok(1) => bytes.push(byte[0]),
            _ => break,
        }
    }
    let head = String::from_utf8_lossy(&bytes).into_owned();
    let length = head
        .lines()
        .find_map(|line| {
            line.to_ascii_lowercase()
                .strip_prefix("content-length:")
                .map(|n| n.trim().parse::<usize>().unwrap())
        })
        .unwrap_or(0);
    let mut body = vec![0u8; length];
    stream.read_exact(&mut body).unwrap();
    head + &String::from_utf8_lossy(&body)
}

/// Reads what is left on `stream` until the peer closes it.
fn read_to_close(stream: &mut TcpStream) -> String {
    let mut rest = Vec::new();
    let _ = stream.read_to_end(&mut rest);
    String::from_utf8_lossy(&rest).into_owned()
}

/// `text` without its `Date` lines, which name the moment of the reply.
fn dateless(text: &str) -> String {
    text.split("\r\n")
        .filter(|line| !line.starts_with("Date: "))
        .collect::<Vec<_>>()
        .join("\r\n")
}

/// The trace of the run in `dir`, each body's HMAC under the run's random key replaced by `_`
/// (ADR 0123 rule 1: a live run draws its key from the host).
fn trace(dir: &Path) -> Value {
    let text = std::fs::read_to_string(dir.join("trace.json")).unwrap();
    let mut value: Value = serde_json::from_str(&text).unwrap();
    fn mask(value: &mut Value) {
        match value {
            Value::Object(map) => {
                for (key, item) in map.iter_mut() {
                    if key == "hmac" {
                        *item = Value::String("_".to_owned());
                    } else {
                        mask(item);
                    }
                }
            }
            Value::Array(items) => items.iter_mut().for_each(mask),
            Value::String(text) if text.contains("\"hmac\"") => {
                // The Una form of a body inside a written value.
                let masked = regex_free_mask(text);
                *text = masked;
            }
            _ => {}
        }
    }
    mask(&mut value);
    value
}

/// `text` with every `"hmac": "<hex>"` written as `"hmac": "_"`.
fn regex_free_mask(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("\"hmac\": \"") {
        let (before, after) = rest.split_at(at + "\"hmac\": \"".len());
        out.push_str(before);
        let end = after.find('"').unwrap_or(after.len());
        out.push('_');
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

/// Whether the trace holds an event of an answer of the host to a right its task still held: no
/// run writes one.
fn has_unanswered(trace: &Value) -> bool {
    trace
        .as_array()
        .unwrap()
        .iter()
        .any(|event| event["outcome"]["kind"] == "unanswered")
}

/// The output lines of a run.
fn output(lines: &[String]) -> Vec<&str> {
    lines.iter().map(String::as_str).collect()
}

/// The language form of `spec/31 §1` rule 6: a task per request that answers with the first
/// segment of its path, and `close` at the host stop.
const ANSWER: &str = r#"module srv

import std.host (Exchange, HttpServer, Reply)

answer(exchange: internal Exchange) -> Unit
  uses @server: HttpServer[reply]
=
  let first = when exchange.request.segments.at(index: 0)
    is Some(segment) -> segment
    is None -> ""
  @server.reply(to: exchange.right, reply: Reply(status: 200, headers: [], body: "hello {first}"))
    if error use unit

pub main() -> Unit
  uses @server: HttpServer[next, reply, close]
  uses @console: Console[print]
  diverges
=
  @console.print("serving")
  tasks at most 1000 at once
    for ever
      let next = attempt @server.next()
      when next
        is Ok(exchange) ->
          start answer(exchange)
        is Err(failure) -> unit
    on stop
      @server.close()
  @console.print("stopped")
"#;

#[test]
fn a_live_server_answers_over_loopback_and_drains_at_the_host_stop() {
    let mut seen: Vec<Value> = Vec::new();
    for engine in ENGINES {
        let port = free_port();
        let dir = package("live_answer", port, ANSWER, engine);
        let mut run = start(&dir, "live_answer", engine, &["--stop-grace", "10"]);
        run.expect("serving");
        let mut stream = connect(port);
        stream
            .write_all(b"GET /abc HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .unwrap();
        let first = read_reply(&mut stream);
        // Keep-alive: a second request on the same connection.
        stream
            .write_all(b"GET /x/y?q=1 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .unwrap();
        let second = read_reply(&mut stream);
        assert_eq!(
            dateless(&first),
            "HTTP/1.1 200 OK\r\nContent-Length: 9\r\ncontent-type: text/plain; charset=utf-8\r\n\r\nhello abc",
            "{engine:?}"
        );
        assert_eq!(
            dateless(&second),
            "HTTP/1.1 200 OK\r\nContent-Length: 7\r\ncontent-type: text/plain; charset=utf-8\r\n\r\nhello x",
            "{engine:?}"
        );
        // The host stop closes the idle keep-alive connection, and the run ends with 0.
        run.terminate();
        assert_eq!(read_to_close(&mut stream), "", "{engine:?}");
        let (code, lines, stderr) = run.end();
        assert_eq!(code, Some(0), "{engine:?}: {stderr}");
        assert_eq!(output(&lines), ["serving", "stopped"], "{engine:?}");
        // After the run, nothing listens: the listener closed at the host stop.
        assert!(
            TcpStream::connect(("127.0.0.1", port)).is_err(),
            "{engine:?}: the listener is still open"
        );
        let trace = trace(&dir);
        assert!(!has_unanswered(&trace), "{engine:?}: {trace}");
        seen.push(trace);
        let _ = std::fs::remove_dir_all(&dir);
    }
    // The interpreter's schedule (`spec/27 §8` rule 2) parks the driver in its third `next`
    // before the started task answers the second request, so the stop, which the test sends
    // after it reads that answer, interrupts that `next`. Native code under the real clock runs
    // the started task on another worker beside the driver (`spec/27 §1` rule 2): on a loaded
    // machine the answer, and the stop, can come before the driver's next iteration start, and
    // then the third `next` never happens (`spec/26 §6` rule 4: a `for ever` ends at the first
    // iteration start after a host stop request). #2741, as #2678 for the hard stop.
    //
    // Across tasks, native code writes its events in the order of real time (`spec/27 §8` rule
    // 1), and an operation's event is written when the operation ends: the started task's
    // `reply` is written after its bytes left. The test reads them and sends the stop, so on a
    // loaded machine the driver can write the stop and the `close` before the started task
    // writes its `reply` (#2875). That is no reply after the close: the peer had the reply
    // before the stop. The engines' traces are compared as `spec/27 §8` rule 4 compares a run
    // whose schedule decides the order across tasks: each task's events in its own order.
    let interpreter = unsequenced(&seen[0]);
    let native = unsequenced(&seen[1]);
    let shorter = without_root_next_before_stop(&interpreter);
    assert!(
        shorter.len() + 1 == interpreter.len(),
        "the interpreter's trace has a `next` that the stop interrupts: {}",
        seen[0]
    );
    assert!(
        allowed_under_the_real_clock(&interpreter, &native, without_root_next_before_stop),
        "the engines' traces differ: {} against {}",
        seen[0],
        seen[1]
    );
}

#[test]
fn the_drain_comparison_accepts_both_timings_of_the_last_next() {
    // #2741: the two traces of the linux-x86-64 run on ef35b0bc2, `reply`'s arguments elided.
    let print = |line: &str| serde_json::json!({"args": {"line": format!("\"{line}\"")}, "capability": "Console", "instance": "host:Console", "op": "print", "outcome": {"kind": "ok", "value": "unit"}});
    let next = || serde_json::json!({"args": {}, "capability": "HttpServer", "instance": "host:HttpServer", "op": "next", "outcome": {"kind": "redacted", "level": "internal"}});
    let reply = |task: &str| serde_json::json!({"args": {}, "capability": "HttpServer", "instance": "host:HttpServer", "op": "reply", "outcome": {"kind": "redacted", "level": "internal"}, "task": task});
    let stop = || serde_json::json!({"outcome": {"kind": "stop"}});
    let close = || serde_json::json!({"args": {}, "capability": "HttpServer", "instance": "host:HttpServer", "op": "close", "outcome": {"kind": "ok", "value": "unit"}});
    let interpreter = vec![
        print("serving"),
        next(),
        reply("s1.1"),
        next(),
        reply("s1.2"),
        next(),
        stop(),
        close(),
        print("stopped"),
    ];
    let native = vec![
        print("serving"),
        next(),
        reply("s1.1"),
        next(),
        reply("s1.2"),
        stop(),
        close(),
        print("stopped"),
    ];
    let shorter = without_root_next_before_stop(&interpreter);
    assert_eq!(native, shorter);
    assert_eq!(shorter.len() + 1, interpreter.len());
    let allowed = |native: &[Value]| {
        allowed_under_the_real_clock(&interpreter, native, without_root_next_before_stop)
    };
    assert!(allowed(&interpreter));
    assert!(allowed(&native));
    // A trace that lost anything else, an earlier `next`, a `reply` or the `close`, is not
    // accepted, and a trace with no `next` right before its `stop` loses nothing.
    for gone in [3, 4, 6] {
        let mut wrong = native.clone();
        wrong.remove(gone);
        assert!(wrong != interpreter && wrong != shorter);
        assert!(!allowed(&wrong), "{gone}");
    }
    assert_eq!(without_root_next_before_stop(&native), native);
    // #2875: the linux-x86-64 order in which the second request's `reply`, written when the
    // reply ends, comes after the driver's `stop` and `close`, with or without the interrupted
    // `next`: each task's events are in their own order, so the trace is accepted.
    let late = vec![
        print("serving"),
        next(),
        reply("s1.1"),
        next(),
        stop(),
        close(),
        reply("s1.2"),
        print("stopped"),
    ];
    assert!(allowed(&late));
    let mut late_interrupted = late.clone();
    late_interrupted.insert(4, next());
    assert!(allowed(&late_interrupted));
    // Its must-fail twins: the late `reply` lost, the `reply` of another task, the driver's own
    // events out of their order, and an extra driver `next` after the stop.
    let mut lost = late.clone();
    lost.remove(6);
    assert!(!allowed(&lost));
    let mut other = late.clone();
    other[6] = reply("s1.3");
    assert!(!allowed(&other));
    let mut swapped = late.clone();
    swapped.swap(4, 5);
    assert!(!allowed(&swapped));
    let mut extra = late.clone();
    extra.insert(5, next());
    assert!(!allowed(&extra));
    // A started task's `next` right before the `stop` is not the driver's, and stays.
    let mut tasked = interpreter.clone();
    tasked[5]["task"] = serde_json::json!("s1.3");
    assert_eq!(without_root_next_before_stop(&tasked), tasked);
}

/// Whether `native`, the events of a native run under the real clock, is a trace that the
/// interpreter's events `interpreter` allow: each task's events, the root's under `""`, are
/// that task's events of `interpreter` in the same order, or those of `interrupted` applied to
/// `interpreter`, which drops the driver's `next` that the stop may interrupt in one engine and
/// not the other. Across tasks native code writes in the order of real time, so the order across
/// tasks is not compared (`spec/27 §8` rules 1 and 4, #2875). O(events · log tasks).
fn allowed_under_the_real_clock(
    interpreter: &[Value],
    native: &[Value],
    interrupted: fn(&[Value]) -> Vec<Value>,
) -> bool {
    let native = per_task(native);
    native == per_task(interpreter) || native == per_task(&interrupted(interpreter))
}

/// `events` by the path of the task that wrote them, the root's and the run's own events, as
/// the `stop`, under `""`, each task's in its own order.
fn per_task(events: &[Value]) -> std::collections::BTreeMap<String, Vec<Value>> {
    let mut tasks: std::collections::BTreeMap<String, Vec<Value>> =
        std::collections::BTreeMap::new();
    for event in events {
        let task = event["task"].as_str().unwrap_or_default().to_owned();
        tasks.entry(task).or_default().push(event.clone());
    }
    tasks
}

/// `events` without the root task's `next` right before the `stop` event, if it has one: the
/// `next` that a host stop interrupts when the driver reached its iteration start before the
/// stop (#2741).
fn without_root_next_before_stop(events: &[Value]) -> Vec<Value> {
    let stop = events
        .iter()
        .position(|event| event["outcome"]["kind"] == "stop" && event.get("op").is_none());
    let interrupted = stop.and_then(|at| at.checked_sub(1)).filter(|&at| {
        events[at]["capability"] == "HttpServer"
            && events[at]["op"] == "next"
            && events[at].get("task").is_none()
    });
    events
        .iter()
        .enumerate()
        .filter(|(at, _)| Some(*at) != interrupted)
        .map(|(_, event)| event.clone())
        .collect()
}

/// A `next` under a `within` of 200 ms with no peer. A deadline can cut the wait of `next`, whose
/// failure is `public` (`spec/31 §1` rule 5 item 1), and `L_srv`, at least `internal` in a
/// package that performs an operation of `HttpServer`, joins the timing label of every `within`,
/// so the checks refuse it with U4001 at the `within` (`spec/27 §5` rule 8, ADR 0116 amendment of
/// 2026-12-09, #2866): no program the checks accept puts `next` under a deadline, and the engines'
/// cut of its wait is tested on the live `Port` of `una-http` (`tests/serve_port.rs`).
const TIMEOUT: &str = r#"module srv

import std.host (HttpServer)
import std.time (millisecond)

pub main() -> Unit
  uses @server: HttpServer[next, reply, close]
  uses @console: Console[print]
=
  let got = attempt @server.next() within 200 * millisecond
  @console.print("done")
  @server.close()
"#;

#[test]
fn next_under_a_within_is_refused_by_the_checks() {
    let port = free_port();
    let dir = package("live_timeout", port, TIMEOUT, Engine::Interpreter);
    for command in ["check", "run"] {
        let out = Command::new(pinned_una::una_with_runtime())
            .env("HOME", env!("CARGO_TARGET_TMPDIR"))
            .env("NO_COLOR", "1")
            .args([command, "."])
            .current_dir(&dir)
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.status.code(), Some(1), "{command}: {text}");
        assert!(
            text.contains("U4001") && text.contains("HttpServer.next"),
            "{command}: {text}"
        );
        assert!(!text.contains("done"), "{command}: {text}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A request task that holds its reply right and computes past the grace period: the host stop
/// ends the accept loop, `close` runs, the `tasks` statement waits for the task, and the hard
/// stop ends the run.
const HARD: &str = r#"module srv

import std.host (Exchange, HttpServer, Reply)

crunch(n: Int) -> Int
=
  let edit total = 0
  for i in 1..n
    total = total + 1
  total

hold(exchange: internal Exchange) -> Unit
  uses @server: HttpServer[reply]
  uses @console: Console[print]
=
  @console.print("holding")
  let spent = crunch(100000000000)
  @server.reply(to: exchange.right, reply: Reply(status: 200, headers: [], body: "late"))
    if error use unit

pub main() -> Unit
  uses @server: HttpServer[next, reply, close]
  uses @console: Console[print]
  diverges
=
  tasks at most 10 at once
    for ever
      let next = attempt @server.next()
      when next
        is Ok(exchange) ->
          start hold(exchange)
        is Err(failure) -> unit
    on stop
      @server.close()
  @console.print("stopped")
"#;

#[test]
fn the_hard_stop_answers_every_held_right_with_503_and_no_event() {
    let mut seen: Vec<Value> = Vec::new();
    for engine in ENGINES {
        let port = free_port();
        let dir = package("live_hard", port, HARD, engine);
        let mut run = start(&dir, "live_hard", engine, &["--stop-grace", "1"]);
        let mut stream = connect(port);
        stream
            .write_all(b"GET /hold HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .unwrap();
        run.expect("holding");
        run.terminate();
        let answer = read_to_close(&mut stream);
        let (code, lines, stderr) = run.end();
        assert_eq!(code, Some(1), "{engine:?}: {stderr}");
        assert!(stderr.contains("[U6007]"), "{engine:?}: {stderr}");
        assert_eq!(output(&lines), ["holding"], "{engine:?}");
        assert_eq!(
            dateless(&answer),
            "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nRetry-After: 1\r\nConnection: close\r\n\r\n",
            "{engine:?}"
        );
        let trace = trace(&dir);
        // No answer of the host appends an event.
        assert!(!has_unanswered(&trace), "{engine:?}: {trace}");
        seen.push(trace);
        let _ = std::fs::remove_dir_all(&dir);
    }
    // The interpreter's schedule (`spec/27 §8` rule 2) parks the driver at its second `next`
    // before the stop arrives, so its trace has that `next`, which the stop interrupts. Native
    // code under the real clock may see the stop before the driver's next iteration start, and
    // then the second `next` never happens (`spec/26 §6` rule 4: a `for ever` ends at the first
    // iteration start after a host stop request). #2678, as #2455 for the drain test.
    let interpreter = unsequenced(&seen[0]);
    let native = unsequenced(&seen[1]);
    let shorter = without_second_root_next(&interpreter);
    assert!(
        shorter.len() + 1 == interpreter.len(),
        "the interpreter's trace has a second `next` at the hard stop: {}",
        seen[0]
    );
    // Across tasks native code writes in the order of real time, so the started task's `print`
    // may be written after the driver's `stop` (`spec/27 §8` rules 1 and 4, #2875).
    assert!(
        allowed_under_the_real_clock(&interpreter, &native, without_second_root_next),
        "the engines' traces differ at the hard stop: {} against {}",
        seen[0],
        seen[1]
    );
}

#[test]
fn the_hard_stop_comparison_accepts_both_timings_of_the_second_next() {
    // #2678: the two traces of the linux-arm64 run on b2a665a39.
    let next = |seq: u64| serde_json::json!({"args": {}, "capability": "HttpServer", "instance": "host:HttpServer", "op": "next", "outcome": {"kind": "redacted", "level": "internal"}, "seq": seq});
    let print = |seq: u64| serde_json::json!({"args": {"line": "\"holding\""}, "capability": "Console", "instance": "host:Console", "op": "print", "outcome": {"kind": "ok", "value": "unit"}, "seq": seq, "task": "s1.1"});
    let stop = |seq: u64| serde_json::json!({"outcome": {"kind": "stop"}, "seq": seq});
    let close = |seq: u64| serde_json::json!({"args": {}, "capability": "HttpServer", "instance": "host:HttpServer", "op": "close", "outcome": {"kind": "ok", "value": "unit"}, "seq": seq});
    let interpreter = Value::Array(vec![next(1), print(2), next(3), stop(4), close(5)]);
    let native = Value::Array(vec![next(1), print(2), stop(3), close(4)]);
    let full = unsequenced(&interpreter);
    let shorter = without_second_root_next(&full);
    assert_eq!(unsequenced(&native), shorter);
    assert_eq!(shorter.len() + 1, full.len());
    // A trace that lost anything else, the task's `print` or the `close`, is not accepted.
    let allowed =
        |native: &[Value]| allowed_under_the_real_clock(&full, native, without_second_root_next);
    assert!(allowed(&full));
    assert!(allowed(&shorter));
    let no_print = Value::Array(vec![next(1), next(2), stop(3), close(4)]);
    let no_close = Value::Array(vec![next(1), print(2), stop(3)]);
    for wrong in [no_print, no_close] {
        let wrong = unsequenced(&wrong);
        assert!(wrong != full && wrong != shorter);
        assert!(!allowed(&wrong));
    }
    // The task's `print` written after the driver's `stop` and `close` is accepted (#2875);
    // the driver's `close` before its `stop` is not.
    assert!(allowed(&unsequenced(&Value::Array(vec![
        next(1),
        stop(2),
        close(3),
        print(4)
    ]))));
    assert!(!allowed(&unsequenced(&Value::Array(vec![
        next(1),
        print(2),
        close(3),
        stop(4)
    ]))));
}

/// The events of `trace` without their `seq`, which counts the events and so shifts when one is
/// missing.
fn unsequenced(trace: &Value) -> Vec<Value> {
    trace
        .as_array()
        .unwrap()
        .iter()
        .map(|event| {
            let mut event = event.clone();
            if let Some(fields) = event.as_object_mut() {
                fields.remove("seq");
            }
            event
        })
        .collect()
}

/// `events` without the root task's second `next`, if it has one.
fn without_second_root_next(events: &[Value]) -> Vec<Value> {
    let second = events
        .iter()
        .enumerate()
        .filter(|(_, event)| event["op"] == "next" && event.get("task").is_none())
        .nth(1)
        .map(|(at, _)| at);
    events
        .iter()
        .enumerate()
        .filter(|(at, _)| Some(*at) != second)
        .map(|(_, event)| event.clone())
        .collect()
}

/// A server that answers each request at once on its own task, without a `tasks` statement:
/// the host stop ends its loop, and a request still being read gets `503`.
const PARTIAL: &str = r#"module srv

import std.host (HttpServer, Reply)

pub main() -> Unit
  uses @server: HttpServer[next, reply, close]
  uses @console: Console[print]
  diverges
=
  @console.print("serving")
  for ever
    let next = attempt @server.next()
    when next
      is Ok(exchange) ->
        @server.reply(to: exchange.right, reply: Reply(status: 200, headers: [], body: "one"))
          if error use unit
      is Err(failure) -> unit
  on stop
    @server.close()
  @console.print("stopped")
"#;

#[test]
fn a_host_stop_refuses_a_request_still_being_read() {
    for engine in ENGINES {
        let port = free_port();
        let dir = package("live_partial", port, PARTIAL, engine);
        let mut run = start(&dir, "live_partial", engine, &["--stop-grace", "10"]);
        run.expect("serving");
        let mut whole = connect(port);
        whole
            .write_all(b"GET /a HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .unwrap();
        let one = read_reply(&mut whole);
        assert!(one.starts_with("HTTP/1.1 200 OK\r\n"), "{engine:?}: {one}");
        // A request whose head has begun and not ended when the stop comes.
        let mut partial = connect(port);
        partial.write_all(b"GET /b HTTP/1.1\r\nHost: 1").unwrap();
        // Its bytes reach the serve thread before the stop does.
        std::thread::sleep(Duration::from_millis(300));
        run.terminate();
        let refused = read_to_close(&mut partial);
        let (code, lines, stderr) = run.end();
        assert_eq!(code, Some(0), "{engine:?}: {stderr}");
        assert_eq!(output(&lines), ["serving", "stopped"], "{engine:?}");
        assert_eq!(
            dateless(&refused),
            "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nRetry-After: 1\r\nConnection: close\r\n\r\n",
            "{engine:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_malformed_target_is_refused_after_the_framing_in_both_engines() {
    // `spec/31 §3` rule 7: the target of §4 is checked after the framing of rule 4, so a
    // malformed target with a declared length over `body` is `413`, and `400` once the
    // framing is valid; a valid target is still served. Both engines read through the host's
    // one request reader, and each refusal answers with `Connection: close`.
    for engine in ENGINES {
        let port = free_port();
        let dir = package("live_target_order", port, ANSWER, engine);
        let mut run = start(&dir, "live_target_order", engine, &[]);
        run.expect("serving");
        for (target, length, status) in [
            ("/a%zz", "99999999", "HTTP/1.1 413 "),
            ("/a%zz", "0", "HTTP/1.1 400 "),
            ("/a#f", "99999999", "HTTP/1.1 413 "),
            ("/a#f", "0", "HTTP/1.1 400 "),
            ("/a", "99999999", "HTTP/1.1 413 "),
        ] {
            let mut stream = connect(port);
            stream
                .write_all(
                    format!(
                        "GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {length}\r\n\r\n"
                    )
                    .as_bytes(),
                )
                .unwrap();
            // The host lingers after a refusal, so the reply is read by its length.
            let answer = read_reply(&mut stream);
            assert!(
                answer.starts_with(status) && answer.contains("\r\nConnection: close\r\n"),
                "{engine:?} {target} {length}: {answer:?}"
            );
        }
        let mut served = connect(port);
        served
            .write_all(b"GET /a HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 0\r\n\r\n")
            .unwrap();
        let answer = read_reply(&mut served);
        assert!(
            answer.starts_with("HTTP/1.1 200 OK\r\n") && answer.ends_with("hello a"),
            "{engine:?}: {answer:?}"
        );
        run.terminate();
        let (code, lines, stderr) = run.end();
        assert_eq!(code, Some(0), "{engine:?}: {stderr}");
        assert_eq!(output(&lines), ["serving", "stopped"], "{engine:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn virtual_time_refuses_a_serve_grant_before_main() {
    for engine in ENGINES {
        let port = free_port();
        let dir = package("live_virtual", port, ANSWER, engine);
        let (code, lines, stderr) = start(&dir, "live_virtual", engine, &["--virtual-time"]).end();
        assert_eq!(code, Some(2), "{engine:?}: {stderr}");
        assert!(
            stderr.contains("`--virtual-time` cannot run with a `serve:` grant"),
            "{engine:?}: {stderr}"
        );
        assert!(lines.is_empty(), "{engine:?}: {lines:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A `serve` module whose `handle` computes for a while before it answers, and whose
/// `on_stop` says that the server stopped. `COUNT` is the length of the computation: long
/// enough that the host stop comes while the request is in flight.
const SERVED: &str = r#"module srv

import std.host (Reply, Request)

crunch(n: Int) -> Int
=
  let edit total = 0
  for i in 1..n
    total = total + 1
  total

pub handle(request: internal Request) -> internal Reply
  uses @console: Console[print]
=
  @console.print("handling")
  let spent = crunch(COUNT)
  Reply(status: 200, headers: [], body: "done")

pub on_stop() -> Unit
  uses @console: Console[print]
=
  @console.print("stopped")
"#;

/// [`SERVED`] for the native engine, whose `handle` waits for the test instead of computing
/// (#2457): after it says `handling` it reads the file `go` of its grant `gate/` until it exists, at most
/// `LIMIT` times, and only then answers. The test makes the file only once the host has taken
/// the stop, so the stop is under way before the reply, whatever the load of the machine.
const SERVED_GATED: &str = r#"module srv

import std.host (Reply, Request)

gate(limit: Int) -> Unit
  uses @files: Files[read]
=
  for i in 1..limit
    let opened = attempt @files.read("go")
    stop when opened.is_ok()

pub handle(request: internal Request) -> internal Reply
  uses @console: Console[print]
  uses @files: Files[read]
=
  @console.print("handling")
  gate(LIMIT)
  Reply(status: 200, headers: [], body: "done")

pub on_stop() -> Unit
  uses @console: Console[print]
=
  @console.print("stopped")
"#;

#[test]
fn a_serve_section_drains_a_request_in_flight_then_runs_on_stop() {
    // `spec/31 §7` rule 4: at a host stop the driver's `next` fails with `Interrupted`, the
    // request in flight is answered by its task, and `on_stop` runs after it, exit code 0.
    for engine in ENGINES {
        serve_section_drains(engine);
    }
}

/// [`a_serve_section_drains_a_request_in_flight_then_runs_on_stop`] in `engine`.
fn serve_section_drains(engine: Engine) {
    let port = free_port();
    let dir = match engine {
        Engine::Interpreter => {
            let program = SERVED.replace("COUNT", "500000");
            package_with("served_drain", port, &program, engine, true)
        }
        // The request's first byte may come late under load (`read`), and the handler waits
        // for the test (`answer`); neither timer may end the exchange first. The poll is bounded
        // so that a run whose test failed before it made the file still ends.
        Engine::Native => {
            let program = SERVED_GATED.replace("LIMIT", "2000000");
            let grants = format!(
                "    serve \"http://127.0.0.1:{port}\"\n      read within 3600 seconds\n      answer within 3600 seconds\n    files \"gate/\" read\n"
            );
            package_granted("served_drain", &grants, &program, engine, true)
        }
    };
    let gate = dir.join("gate");
    if engine == Engine::Native {
        std::fs::create_dir_all(&gate).unwrap();
    }
    let mut run = start(&dir, "served_drain", engine, &["--stop-grace", "60"]);
    // A connection that sends nothing, accepted before the request's (one acceptor takes the
    // kernel's queue in order): the host stop closes it, as an idle connection, only after the
    // run is stopping (`spec/31 §6` rules 3 and 9), so its end is the event that says so.
    let idle = (engine == Engine::Native).then(|| connect(port));
    let mut stream = connect(port);
    stream
        .write_all(b"GET /work HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
        .unwrap();
    run.expect("handling");
    run.terminate();
    if let Some(mut idle) = idle {
        stopping_observed(&mut idle);
        std::fs::write(gate.join("go"), "go").unwrap();
    }
    let answer = read_reply(&mut stream);
    let (code, lines, stderr) = run.end();
    assert_eq!(code, Some(0), "{engine:?}: {stderr}");
    assert_eq!(output(&lines), ["handling", "stopped"], "{engine:?}");
    assert_eq!(
        dateless(&answer),
        "HTTP/1.1 200 OK\r\nContent-Length: 4\r\ncontent-type: text/plain; charset=utf-8\r\nConnection: close\r\n\r\ndone",
        "{engine:?}"
    );
    let trace = trace(&dir);
    let steps: Vec<(&str, &str)> = trace
        .as_array()
        .unwrap()
        .iter()
        .map(|event| {
            let step = event["op"]
                .as_str()
                .or_else(|| event["outcome"]["kind"].as_str());
            (step.unwrap(), event["task"].as_str().unwrap_or(""))
        })
        .collect();
    match engine {
        // The interpreter's schedule (`spec/27 §8` rule 2): after its `start` the driver goes on
        // to its second `next` and parks there, and only then does the started task run and
        // print. The stop interrupts that `next`; the driver runs at the task's next switch,
        // ends its loop with `stop` and waits at the statement's end; the task replies, and
        // `on_stop` prints last, on the root task.
        Engine::Interpreter => assert_eq!(
            steps,
            [
                ("next", ""),
                ("print", "s1.1"),
                ("next", ""),
                ("stop", ""),
                ("reply", "s1.1"),
                ("print", "")
            ],
            "{engine:?}: {trace}"
        ),
        // The gate's reads of `go` are the started task's, between its `print` and its
        // `reply`; the order is checked without them.
        Engine::Native => {
            let read = ("read", "s1.1");
            let first = steps.iter().position(|step| *step == read);
            let last = steps.iter().rposition(|step| *step == read);
            let (Some(first), Some(last)) = (first, last) else {
                panic!("{engine:?}: the gate read nothing: {trace}");
            };
            assert!(
                steps[first..=last]
                    .iter()
                    .all(|step| step.1 != "s1.1" || *step == read),
                "{engine:?}: {trace}"
            );
            let ungated: Vec<(&str, &str)> =
                steps.iter().copied().filter(|step| *step != read).collect();
            assert!(native_drain_order(&ungated), "{engine:?}: {trace}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Waits until the host closes `idle`, a connection it accepted and that sent no byte: at a host
/// stop a serve thread closes such a connection only after the run is stopping, so that every
/// reply from then on carries `Connection: close` (`spec/31 §6` rule 9). It panics on any other
/// end: bytes (no answer is due to a connection that sent nothing), a reset (a connection the
/// listener still held when it closed, so not a sign that the run is stopping) or the read
/// timeout of [`connect`].
fn stopping_observed(idle: &mut TcpStream) {
    let mut rest = Vec::new();
    match idle.read_to_end(&mut rest) {
        Ok(0) => {}
        other => panic!(
            "the idle connection did not end by the host stop: {other:?}, {:?}",
            String::from_utf8_lossy(&rest)
        ),
    }
}

/// Whether `steps`, the `(step, task)` pairs of a native run of [`serve_section_drains`] under
/// the real clock, are in an order that some timing gives (#2455). There the order across tasks
/// is real time and a run is compared task by task (`spec/27 §8` rules 1 and 4):
/// - the root task has `next`, then either a second `next`, which the stop interrupts, or none,
///   when the stop came before the driver's next iteration start (`spec/26 §6` rule 4: a `for
///   ever` ends at the first iteration start after a host stop request, and a `next` that waits
///   at the request, or starts after it, fails with `Interrupted`), then `stop` and `on_stop`'s
///   `print`;
/// - the started task `s1.1` has its `print`, then its `reply`;
/// - and what holds under every timing: the task starts after the driver's first `next` ends,
///   and `on_stop` runs after every started task has ended (`spec/31 §7` rule 4).
fn native_drain_order(steps: &[(&str, &str)]) -> bool {
    let of = |task: &str| -> Vec<&str> {
        steps
            .iter()
            .filter(|(_, t)| *t == task)
            .map(|(step, _)| *step)
            .collect()
    };
    let root = of("");
    let started = of("s1.1");
    let roots_allowed =
        root == ["next", "stop", "print"] || root == ["next", "next", "stop", "print"];
    roots_allowed
        && started == ["print", "reply"]
        && root.len() + started.len() == steps.len()
        && steps.first() == Some(&("next", ""))
        && steps.last() == Some(&("print", ""))
}

#[test]
fn the_native_drain_order_accepts_exactly_the_orders_some_timing_gives() {
    // #2455: the trace of the hosted run that failed, and the one the interpreter's schedule
    // gives, are accepted; the stop may also come before or after the task's events.
    for steps in [
        &[
            ("next", ""),
            ("print", "s1.1"),
            ("stop", ""),
            ("reply", "s1.1"),
            ("print", ""),
        ][..],
        &[
            ("next", ""),
            ("print", "s1.1"),
            ("next", ""),
            ("stop", ""),
            ("reply", "s1.1"),
            ("print", ""),
        ],
        &[
            ("next", ""),
            ("next", ""),
            ("print", "s1.1"),
            ("reply", "s1.1"),
            ("stop", ""),
            ("print", ""),
        ],
    ] {
        assert!(native_drain_order(steps), "{steps:?}");
    }
    // Each breaks a rule that holds under every timing.
    for steps in [
        // A third `next`: the loop ends at the iteration start after the stop.
        &[
            ("next", ""),
            ("print", "s1.1"),
            ("next", ""),
            ("next", ""),
            ("stop", ""),
            ("reply", "s1.1"),
            ("print", ""),
        ][..],
        // No `stop`.
        &[
            ("next", ""),
            ("print", "s1.1"),
            ("next", ""),
            ("reply", "s1.1"),
            ("print", ""),
        ],
        // The task's `reply` before its `print`.
        &[
            ("next", ""),
            ("reply", "s1.1"),
            ("print", "s1.1"),
            ("stop", ""),
            ("print", ""),
        ],
        // No `reply`.
        &[("next", ""), ("print", "s1.1"), ("stop", ""), ("print", "")],
        // The task before the driver's first `next`.
        &[
            ("print", "s1.1"),
            ("next", ""),
            ("stop", ""),
            ("reply", "s1.1"),
            ("print", ""),
        ],
        // `on_stop` before the task has drained.
        &[
            ("next", ""),
            ("print", "s1.1"),
            ("stop", ""),
            ("print", ""),
            ("reply", "s1.1"),
        ],
        // An event of another task.
        &[
            ("next", ""),
            ("print", "s1.1"),
            ("stop", ""),
            ("reply", "s1.1"),
            ("print", "s1.2"),
            ("print", ""),
        ],
    ] {
        assert!(!native_drain_order(steps), "{steps:?}");
    }
}

/// A server of one request, whose exchange `one` takes; `BODY` is the body of `one`.
const ONE_REQUEST: &str = r#"module srv

import std.host (Exchange, HttpServer, Reply)

drop_it(exchange: internal Exchange) -> Unit = unit

one(exchange: internal Exchange) -> Unit
  uses @server: HttpServer[reply]
=
BODY
pub main() -> Unit
  uses @server: HttpServer[next, reply]
=
  let next = attempt @server.next()
  when next
    is Ok(exchange) -> one(exchange)
    is Err(failure) -> unit
"#;

/// A `serve` section whose `handle` returns a reply that can be sent for `/a` alone: a `204` has
/// no body.
const ONE_SECTION: &str = r#"module srv

import std.host (Reply, Request)

pub handle(request: internal Request) -> internal Reply
=
  let body = if request.target == "/a" then "" else "x"
  Reply(status: 204, headers: [], body: body)
"#;

/// The status line's code that the peer reads for a request of `target`, and the trace of the
/// run of `program` that answers it, whose events are numbered from 1 with no gap.
fn one_request(
    name: &str,
    program: &str,
    engine: Engine,
    served: bool,
    target: &str,
) -> (String, Value) {
    let port = free_port();
    let dir = package_with(name, port, program, engine, served);
    let run = start(&dir, name, engine, &[]);
    let mut stream = connect(port);
    stream
        .write_all(format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").as_bytes())
        .unwrap();
    let reply = read_reply(&mut stream);
    if served {
        run.terminate();
    }
    let (code, _, stderr) = run.end();
    assert_eq!(code, Some(0), "{name} {engine:?} {target}: {stderr}");
    let trace = trace(&dir);
    for (at, event) in trace.as_array().unwrap().iter().enumerate() {
        assert_eq!(event["seq"], at + 1, "{name} {engine:?} {target}: {trace}");
    }
    assert!(
        !has_unanswered(&trace),
        "{name} {engine:?} {target}: {trace}"
    );
    let _ = std::fs::remove_dir_all(&dir);
    let status = reply.split(' ').nth(1).unwrap_or_default().to_owned();
    (status, trace)
}

#[test]
fn a_trace_does_not_say_whether_the_program_or_the_host_answered() {
    // The target of a request is `internal` and a run's trace is `public` (`spec/11 §7`, ADR 0123
    // rule 4.5). For `/a` the program replies, or moves the right to a task that never replies;
    // for `/b` the host answers the right that the task still holds. Both traces are the same,
    // their numbers included, and the peer reads the status that the rules give.
    let reply = "@server.reply(to: exchange.right, reply: Reply(status: 500, headers: [], body: \"\"))\n      if error use unit\n";
    let refused = "  let body = if exchange.request.target == \"/a\" then \"\" else \"x\"\n  @server.reply(to: exchange.right, reply: Reply(status: 204, headers: [], body: body))\n    if error use unit\n";
    for (name, body, statuses) in [
        (
            "one_reply",
            format!("  if exchange.request.target == \"/a\"\n    {reply}"),
            ["500", "500"],
        ),
        (
            "one_start",
            "  if exchange.request.target == \"/a\"\n    tasks\n      start drop_it(exchange)\n"
                .to_owned(),
            ["500", "500"],
        ),
        ("one_refused", refused.to_owned(), ["204", "500"]),
    ] {
        let program = ONE_REQUEST.replace("BODY\n", &format!("{body}\n"));
        for engine in ENGINES {
            let (status, trace) = one_request(name, &program, engine, false, "/a");
            let (host_status, host_trace) = one_request(name, &program, engine, false, "/b");
            assert_eq!([status, host_status], statuses, "{name} {engine:?}");
            assert_eq!(trace, host_trace, "{name} {engine:?}");
        }
    }
}

#[test]
fn a_trace_does_not_say_whether_the_reply_of_a_serve_section_was_sent() {
    // As above for the host's driver. Whether its second `next` comes before the stop is a matter
    // of time in native code (see `the_hard_stop_answers_every_held_right_with_503_and_no_event`),
    // so the traces are compared without it.
    for engine in ENGINES {
        let (status, trace) = one_request("one_section", ONE_SECTION, engine, true, "/a");
        let (host_status, host_trace) = one_request("one_section", ONE_SECTION, engine, true, "/b");
        assert_eq!([status, host_status], ["204", "500"], "{engine:?}");
        assert_eq!(
            without_second_root_next(&unsequenced(&trace)),
            without_second_root_next(&unsequenced(&host_trace)),
            "{engine:?}"
        );
    }
}

#[test]
fn a_serve_section_at_the_hard_stop_answers_503_and_skips_on_stop() {
    // ADR 0123 rule 18: past the grace period every task is cancelled, the right in flight is
    // answered `503`, `on_stop` does not run, and the run ends with U6007.
    for engine in ENGINES {
        serve_section_hard_stop(engine);
    }
}

/// [`a_serve_section_at_the_hard_stop_answers_503_and_skips_on_stop`] in `engine`.
fn serve_section_hard_stop(engine: Engine) {
    let port = free_port();
    let program = SERVED.replace("COUNT", "100000000000");
    let dir = package_with("served_hard", port, &program, engine, true);
    let mut run = start(&dir, "served_hard", engine, &["--stop-grace", "1"]);
    let mut stream = connect(port);
    stream
        .write_all(b"GET /work HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
        .unwrap();
    run.expect("handling");
    run.terminate();
    let answer = read_to_close(&mut stream);
    let (code, lines, stderr) = run.end();
    assert_eq!(code, Some(1), "{engine:?}: {stderr}");
    assert!(stderr.contains("[U6007]"), "{engine:?}: {stderr}");
    assert_eq!(output(&lines), ["handling"], "{engine:?}");
    assert_eq!(
        dateless(&answer),
        "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nRetry-After: 1\r\nConnection: close\r\n\r\n",
        "{engine:?}"
    );
    assert!(!has_unanswered(&trace(&dir)), "{engine:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The probe of the serve hunt (#1674): a request task whose recursion depth depends on
/// `secret` data and on the length of the request's body. Past `--task-depth` the task ends
/// alone and its right is answered `500`, otherwise the program's `200` goes out, so a peer
/// could recover `key` by a binary search on the body's length. `DEPTH_LABEL` is the label of
/// `key` and of `deep`'s parameter.
const DEPTH_PROBE: &str = r#"module srv

import std.host (Exchange, HttpServer, Reply)

deep(n: DEPTH_LABEL Int) -> DEPTH_LABEL Int
=
  if n <= 0
    0
  else
    1 + deep(n - 1)

answer(exchange: internal Exchange, key: DEPTH_LABEL Int) -> Unit
  uses @server: HttpServer[reply]
=
  let d = deep(key - exchange.request.body.len)
  @server.reply(to: exchange.right, reply: Reply(status: 200, headers: [], body: "ok"))
    if error use unit

pub main() -> Unit
  uses @server: HttpServer[next, reply, close]
  uses @console: Console[print]
  diverges
=
  let key: DEPTH_LABEL Int = 4321
  @console.print("serving")
  tasks at most 1000 at once
    for ever
      let next = attempt @server.next()
      when next
        is Ok(exchange) ->
          start answer(exchange, key: key)
        is Err(failure) -> unit
    on stop
      @server.close()
  @console.print("stopped")
"#;

/// The status line of the reply to a `POST` of `n` bytes.
fn status_of_body(port: u16, n: usize) -> String {
    let mut stream = connect(port);
    let mut request =
        format!("POST / HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {n}\r\n\r\n").into_bytes();
    request.extend(std::iter::repeat_n(b'a', n));
    stream.write_all(&request).unwrap();
    let reply = read_reply(&mut stream);
    reply.lines().next().unwrap_or_default().to_owned()
}

/// The review's probe of #1674: the depth is chosen by a function value that data labeled
/// `label` picks, a recursive lambda or a trivial one.
fn value_probe(label: &str) -> String {
    DEPTH_PROBE
        .replace(
            "deep(n: DEPTH_LABEL Int) -> DEPTH_LABEL Int",
            "deep(n: internal Int) -> internal Int",
        )
        .replace(
            "  let d = deep(key - exchange.request.body.len)\n",
            "  let a = fn() -> deep(5000)\n  let b = fn() -> 0\n  let f = if key > exchange.request.body.len then a else b\n  let d = f()\n",
        )
        .replace("DEPTH_LABEL", label)
}

/// Review 3 of #1678: a `start` in a generic function, whose type parameter `main` instantiates
/// with `KEY_LABEL Int`; the task recurses through a generic function on the key minus the body's
/// length. `serve_all` says whether the function that starts the task is generic, `answer`
/// whether the task's own function is.
fn generic_probe(label: &str, serve_all: bool, answer: bool) -> String {
    let form = |generic: bool| {
        if generic {
            ("[T: Integer]", "T")
        } else {
            ("", "internal Int")
        }
    };
    let ((serve, serve_key), (answer, answer_key)) = (form(serve_all), form(answer));
    GENERIC_PROBE
        .replace(
            "SERVE_ALL",
            &format!("serve_all{serve}(key: {serve_key}) -> Unit"),
        )
        .replace(
            "ANSWER",
            &format!("answer{answer}(exchange: internal Exchange, key: {answer_key}) -> Unit"),
        )
        .replace("KEY_LABEL", label)
}

const GENERIC_PROBE: &str = r#"module srv

import std.host (Exchange, HttpServer, Reply)

deep[T: Integer](n: T, i: internal Int) -> internal Int
=
  if n.to_int() - i <= 0
    0
  else
    1 + deep(n, i: i + 1)

ANSWER
  uses @server: HttpServer[reply]
=
  let d = deep(key, i: exchange.request.body.len)
  @server.reply(to: exchange.right, reply: Reply(status: 200, headers: [], body: "ok"))
    if error use unit

SERVE_ALL
  uses @server: HttpServer[next, reply, close]
  diverges
=
  tasks at most 1000 at once
    for ever
      let next = attempt @server.next()
      when next
        is Ok(exchange) ->
          start answer(exchange, key: key)
        is Err(failure) -> unit
    on stop
      @server.close()

pub main() -> Unit
  uses @server: HttpServer[next, reply, close]
  uses @console: Console[print]
  diverges
=
  let key: KEY_LABEL Int = 4321
  @console.print("serving")
  serve_all(key)
  @console.print("stopped")
"#;

#[test]
fn a_task_whose_depth_depends_on_secret_data_is_refused_before_it_serves() {
    // ADR 0123 IF6, #1674: `una run` and `una build` check first, so neither engine binds the
    // listener, and no peer can query the depth.
    let probes = [
        (
            "depth_secret",
            DEPTH_PROBE.replace("DEPTH_LABEL", "secret"),
            "U4003",
            "31:11",
        ),
        ("depth_value", value_probe("secret"), "U4003", "34:11"),
        (
            "depth_generic",
            generic_probe("secret", true, true),
            "U4003",
            "28:11",
        ),
        // ADR 0117, amendment of 2026-12-11, B: no effect follows a recursion that data of a type
        // parameter decide, whatever the callers give; `depth_generic_internal` is the edit.
        (
            "depth_generic_effect",
            generic_probe("internal", false, true),
            "U4002",
            "16:3",
        ),
    ];
    for (name, program, code, at) in probes {
        refused_before_serving(name, &program, code, at);
    }
}

/// Checks that `una run` and `una build` of `program` both refuse it with `code` at `at` of
/// `src/srv.una`, and that nothing listens on its port.
fn refused_before_serving(name: &str, program: &str, code: &str, at: &str) {
    let port = free_port();
    let dir = package(name, port, program, Engine::Interpreter);
    // Neither needs a test flag to serve (`spec/31 §1` rule 10), so neither has one here.
    for verb in ["run", "build"] {
        let out = Command::new(pinned_una::una_with_runtime())
            .env("HOME", env!("CARGO_TARGET_TMPDIR"))
            .env_remove("UNA_TEST_RUN_SERVER")
            .env("NO_COLOR", "1")
            .args([verb, "."])
            .current_dir(&dir)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{name} {verb}: {stderr}");
        assert!(
            stderr.contains(&format!("[{code}]")) && stderr.contains(&format!("src/srv.una:{at}")),
            "{name} {verb}: {stderr}"
        );
        // A program refused for the effect alone has no fault in its start.
        assert!(
            code != "U4002" || !stderr.contains("[U4003]"),
            "{name} {verb}: {stderr}"
        );
        assert!(
            TcpStream::connect(("127.0.0.1", port)).is_err(),
            "{name} {verb}: a listener is open"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_task_whose_depth_depends_on_internal_data_answers_500_past_its_depth() {
    // The twin, accepted: the depth depends only on `internal` data, which a reply accepts, so
    // the `500` of a task that ends alone reveals no more than its reply could. Both engines
    // answer the same: `200` below `--task-depth` (1000), `500` past it.
    let twins = [
        (
            "depth_internal",
            DEPTH_PROBE.replace("DEPTH_LABEL", "internal"),
            4000,
        ),
        ("depth_value_internal", value_probe("internal"), 5000),
        (
            "depth_generic_internal",
            generic_probe("internal", false, false),
            4000,
        ),
    ];
    for engine in ENGINES {
        for (name, program, long) in &twins {
            internal_twin(name, program, *long, engine);
        }
    }
}

/// Serves the `internal` twin `program` in `engine`: `200` for a body of `long` bytes, whose
/// task stays below `--task-depth`, `500` for an empty one, whose task ends alone. Its
/// recursion stands under a branch on `internal` data, so the task ends alone with no line on
/// stderr and no `aborted` event (ADR 0117 amendment of 2026-12-11, D); the `500` is IF6's.
fn internal_twin(name: &str, program: &str, long: usize, engine: Engine) {
    {
        let port = free_port();
        let dir = package(name, port, program, engine);
        let mut run = start(&dir, name, engine, &["--stop-grace", "10"]);
        run.expect("serving");
        assert_eq!(
            status_of_body(port, long),
            "HTTP/1.1 200 OK",
            "{name} {engine:?}"
        );
        assert_eq!(
            status_of_body(port, 0),
            "HTTP/1.1 500 Internal Server Error",
            "{engine:?}"
        );
        run.terminate();
        let (code, lines, stderr) = run.end();
        assert_eq!(code, Some(0), "{engine:?}: {stderr}");
        assert_eq!(output(&lines), ["serving", "stopped"], "{engine:?}");
        assert!(!stderr.contains("ended alone"), "{engine:?}: {stderr}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A backend on `127.0.0.1` that answers every request `200` with the body `ok` at once and
/// closes, on a thread of its own: its port.
fn backend() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            std::thread::spawn(move || {
                let mut head = Vec::new();
                let mut byte = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") {
                    match stream.read(&mut byte) {
                        Ok(1) => head.push(byte[0]),
                        _ => return,
                    }
                }
                let _ = stream.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                );
            });
        }
    });
    port
}

/// A pool of `WORKERS` tasks, each of which loops on `next`, then an `Http` call to the backend
/// on port `BACK`, then answers `200` with what the backend's status was: a program shape the
/// checker accepts, where every task but those answering waits in `next`.
const POOL: &str = r#"module srv

import std.host (HttpServer, Reply)

worker(n: Int) -> Unit
  uses @server: HttpServer[next, reply]
  uses @http: Http[get]
  diverges
=
  for ever
    let next = attempt @server.next()
    when next
      is Ok(exchange) ->
        let back = attempt @http.get("http://127.0.0.1:BACK/", headers: [], key_name: None)
        let body = when back
          is Ok(reply) -> "backend {reply.status}"
          is Err(failure) -> "backend failed"
        @server.reply(to: exchange.right, reply: Reply(status: 200, headers: [], body: body))
          if error use unit
      is Err(failure) -> unit

pub main() -> Unit
  uses @server: HttpServer[next, reply, close]
  uses @http: Http[get]
  uses @console: Console[print]
  diverges
=
  @console.print("serving")
  tasks at most 1000 at once
    for n in 1..(WORKERS + 1)
      start worker(n)
  @console.print("stopped")
"#;

/// Sends `GET /` on a fresh connection to `port` and reads the reply, on a thread of its own:
/// the reply without its `Date` line, and how long it took.
fn request_on_thread(port: u16) -> std::thread::JoinHandle<(String, Duration)> {
    std::thread::spawn(move || {
        let started = Instant::now();
        let mut stream = connect(port);
        stream
            .write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
            .unwrap();
        (dateless(&read_reply(&mut stream)), started.elapsed())
    })
}

/// Runs [`POOL`] with `workers` tasks and `--io-threads` `helpers` in `engine`, sends `requests`
/// requests one after another, then `requests` at once, and checks that every one is answered
/// `200` by the backend's reply, each within 5 seconds, before the grant's
/// `answer within 10 seconds` would answer `503`.
fn pool_answers(name: &str, engine: Engine, workers: usize, helpers: usize, requests: usize) {
    let back = backend();
    let port = free_port();
    let program = POOL
        .replace("BACK", &back.to_string())
        .replace("WORKERS", &workers.to_string());
    let grants = format!(
        "    serve \"http://127.0.0.1:{port}\"\n      answer within 10 seconds\n    http \"http://127.0.0.1:{back}\" get\n"
    );
    let dir = package_granted(name, &grants, &program, engine, false);
    let threads = helpers.to_string();
    let mut run = start(
        &dir,
        name,
        engine,
        &["--io-threads", &threads, "--stop-grace", "5"],
    );
    run.expect("serving");
    let bound = Duration::from_secs(5);
    let one_by_one = (0..requests).map(|_| request_on_thread(port).join().unwrap());
    let one_by_one: Vec<_> = one_by_one.collect();
    let at_once: Vec<_> = (0..requests).map(|_| request_on_thread(port)).collect();
    let at_once = at_once.into_iter().map(|sent| sent.join().unwrap());
    for (reply, took) in one_by_one.into_iter().chain(at_once) {
        assert_eq!(
            reply,
            "HTTP/1.1 200 OK\r\nContent-Length: 11\r\ncontent-type: text/plain; charset=utf-8\r\nConnection: close\r\n\r\nbackend 200",
            "{name} ({engine:?}, {workers} waiters, {helpers} helpers) after {took:?}"
        );
        assert!(
            took < bound,
            "{name} ({engine:?}, {workers} waiters, {helpers} helpers): {took:?}"
        );
    }
    run.terminate();
    let (code, lines, stderr) = run.end();
    assert_eq!(code, Some(0), "{name} ({engine:?}): {stderr}");
    assert_eq!(
        output(&lines),
        ["serving", "stopped"],
        "{name} ({engine:?})"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// #1723 (the hunt of #1011, H1 (a)): in native code a waiting `next` held a helper of the I/O
/// pool for its whole wait, and `Http`'s lookup and connection need one too. With
/// `--io-threads 1` and two tasks waiting in `next`, the request task's `Http` call never
/// started, and the request got `503` at `answer`; the interpreter answered `200`. A waiting
/// `next` now parks on the reactor and holds no helper, so both engines answer `200`.
#[test]
fn waiting_next_calls_do_not_starve_the_http_pool() {
    for engine in ENGINES {
        pool_answers("live_pool_starve", engine, 2, 1, 1);
    }
}

/// #1723, the limit: more tasks waiting in `next` than helpers in the I/O pool, 64 waiters over
/// 2 helpers, and 8 requests one after another, then 8 at once, each of which makes an `Http`
/// call: every request is delivered and answered `200`, in both engines. Before the fix, native
/// code answered the first one `503` at `answer`: its `Http` call queued behind waits that no
/// signal ended. A wait holds no thread, so the number of waiters is bounded by the tasks only;
/// each signal of the engine wakes O(1) waiters, and each look of a parked waiter costs
/// O(log p) for the p parked ones.
#[test]
fn more_next_waiters_than_helpers_still_deliver_and_answer() {
    for engine in ENGINES {
        pool_answers("live_pool_limit", engine, 64, 2, 8);
    }
}

/// Runs [`SERVED`] with `handle` computing `count` steps, under one grant of `once` places, with
/// `args`, sends `early` requests whose peers leave after 50 ms, and waits until `handle` has
/// begun `running` times: the run, still going, and its port.
fn served_early(
    name: &str,
    engine: Engine,
    once: usize,
    count: &str,
    early: usize,
    running: usize,
    args: &[&str],
) -> (Running, u16, PathBuf) {
    let port = free_port();
    let program = SERVED.replace("COUNT", count);
    let grants = format!("    serve \"http://127.0.0.1:{port}\"\n      at most {once} at once\n");
    let dir = package_granted(name, &grants, &program, engine, true);
    let mut run = start(&dir, name, engine, args);
    for _ in 0..early {
        let mut stream = connect(port);
        stream
            .write_all(b"GET /a HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .unwrap();
        std::thread::sleep(Duration::from_millis(50));
        drop(stream);
    }
    run.expect_times("handling", running);
    (run, port, dir)
}

/// #1724 (the hunt of #1011, H2): the `serve` section's `tasks` statement is bounded by the sum
/// of `/once` over the run's `serve:` grants (`spec/31 §7` rule 4, decision S6-D6), so a place
/// of the driver's tasks is given back only when `handle`'s task ends, not when its exchange
/// ends. Before, a peer that left freed its exchange's `/once` place while `handle` kept
/// running, and with `at most 2 at once` ten requests closed early left ten `handle` tasks
/// running at once, in both engines. Now two run, and the driver waits at `start` for a place.
#[test]
fn the_serve_section_runs_no_more_handle_tasks_than_once() {
    for engine in ENGINES {
        let (mut run, _, dir) = served_early(
            "served_once",
            engine,
            2,
            "100000000000",
            10,
            2,
            &["--stop-grace", "1"],
        );
        // Two began; no third begins while they run.
        run.collect_for(Duration::from_secs(1));
        let handling = run.seen.iter().filter(|line| *line == "handling").count();
        assert_eq!(
            handling, 2,
            "{engine:?}: {handling} `handle` tasks ran under `at most 2 at once`"
        );
        run.terminate();
        let (code, lines, stderr) = run.end();
        assert_eq!(code, Some(1), "{engine:?}: {stderr}");
        assert!(stderr.contains("[U6007]"), "{engine:?}: {stderr}");
        assert_eq!(output(&lines), ["handling", "handling"], "{engine:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// #1724: the place of a driver's task is given back when its `handle` ends. Under
/// `at most 1 at once`, three peers that leave early and then three kept connections: every
/// `handle` runs, one after another, and each kept connection is answered `200`. A bound that
/// never gave a place back would answer the kept ones `503` at `answer`.
///
/// Each early peer leaves once its own `handle` has begun (#2360). A peer that leaves while its
/// request still waits for delivery ends its exchange there, and its request never reaches
/// `handle` (ADR 0123 rule 14): leaving 50 ms after the request, as the peers of
/// [`served_early`] do, raced the previous `handle` on a loaded machine, which then printed
/// `handling` five times, not six.
#[test]
fn a_driver_task_s_place_is_given_back_when_handle_ends() {
    for engine in ENGINES {
        let (mut run, port, dir) = served_early(
            "served_freed",
            engine,
            1,
            "1000",
            0,
            0,
            &["--stop-grace", "10"],
        );
        for begun in 1..=3 {
            let mut stream = connect(port);
            stream
                .write_all(b"GET /a HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
                .unwrap();
            run.expect_times("handling", begun);
            drop(stream);
        }
        for _ in 0..3 {
            let mut stream = connect(port);
            stream
                .write_all(b"GET /b HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
                .unwrap();
            assert_eq!(
                dateless(&read_reply(&mut stream)),
                "HTTP/1.1 200 OK\r\nContent-Length: 4\r\ncontent-type: text/plain; charset=utf-8\r\nConnection: close\r\n\r\ndone",
                "{engine:?}"
            );
        }
        run.expect_times("handling", 6);
        run.terminate();
        let (code, lines, stderr) = run.end();
        assert_eq!(code, Some(0), "{engine:?}: {stderr}");
        assert_eq!(output(&lines).last(), Some(&"stopped"), "{engine:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// #1682: a request task that recurses on `internal` request data and holds a `secret` key that
/// decides none of its calls, accepted by the precise depth rule. `KEY` is the key's value.
const HOLDS_SECRET: &str = r#"module srv

import std.host (Exchange, HttpServer, Reply)

deep(n: internal Int) -> internal Int
=
  if n <= 0
    0
  else
    1 + deep(n - 1)

answer(exchange: internal Exchange, key: secret Int) -> Unit
  uses @server: HttpServer[reply]
=
  let d = deep(4000 - exchange.request.body.len)
  let masked: secret Int = key * 2 + 1
  @server.reply(to: exchange.right, reply: Reply(status: 200, headers: [], body: "ok"))
    if error use unit

pub main() -> Unit
  uses @server: HttpServer[next, reply, close]
  uses @console: Console[print]
  diverges
=
  let key: secret Int = KEY
  @console.print("serving")
  tasks at most 1000 at once
    for ever
      let next = attempt @server.next()
      when next
        is Ok(exchange) ->
          start answer(exchange, key: key)
        is Err(failure) -> unit
    on stop
      @server.close()
  @console.print("stopped")
"#;

#[test]
fn a_task_holding_a_secret_that_decides_no_call_answers_by_its_request_alone() {
    // #1682: the task is accepted, and whether it ends alone past `--task-depth` follows the
    // request's length only: with two keys, both engines answer `200` for a body of 4000 bytes
    // (depth 0) and `500` for an empty one (depth 4000, past the default 1000).
    for engine in ENGINES {
        for key in ["1", "4321"] {
            internal_twin(
                &format!("holds_secret_{key}"),
                &HOLDS_SECRET.replace("KEY", key),
                4000,
                engine,
            );
        }
    }
}

/// `examples/health` (ADR 0123, "A health endpoint") in a fresh temporary directory, its grant
/// moved to `port`; built natively for `engine`.
fn health_example(port: u16, engine: Engine) -> PathBuf {
    example_copy(
        "health",
        &["src/health.una"],
        "127.0.0.1:8080",
        port,
        engine,
    )
}

/// The example `name` in a fresh temporary directory, its `ita.lock` and `sources` copied, its
/// serve grant on `address` moved to `port`; built natively for `engine`.
fn example_copy(name: &str, sources: &[&str], address: &str, port: u16, engine: Engine) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "una-serve-live-{name}-{engine:?}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let example = root().join("examples").join(name);
    for file in std::iter::once(&"ita.lock").chain(sources) {
        std::fs::copy(example.join(file), dir.join(file)).unwrap();
    }
    let manifest = std::fs::read_to_string(example.join("ita.una")).unwrap();
    assert!(
        manifest.contains(&format!("\"http://{address}\"")),
        "{manifest}"
    );
    std::fs::write(
        dir.join("ita.una"),
        manifest.replace(address, &format!("127.0.0.1:{port}")),
    )
    .unwrap();
    if engine == Engine::Native {
        runtime();
        let built = Command::new(pinned_una::una_with_runtime())
            .env("HOME", env!("CARGO_TARGET_TMPDIR"))
            .env("NO_COLOR", "1")
            .args(["build", "."])
            .current_dir(&dir)
            .output()
            .unwrap();
        assert_eq!(built.status.code(), Some(0), "{name}: {built:?}");
    }
    dir
}

/// Sends each `(method, target, status, ends)` to the server on `port`, one connection each, and
/// checks that the reply starts with `status` and ends with `ends`.
fn answers(port: u16, what: &str, engine: Engine, cases: &[(&str, &str, &str, &str)]) {
    for (method, target, status, ends) in cases {
        let mut stream = connect(port);
        stream
            .write_all(
                format!(
                    "{method} {target} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 0\r\n\r\n"
                )
                .as_bytes(),
            )
            .unwrap();
        let answer = read_reply(&mut stream);
        assert!(
            answer.starts_with(status) && answer.ends_with(ends),
            "{what} {engine:?} {method} {target}: {answer:?}"
        );
    }
}

#[test]
fn the_orders_example_answers_without_its_store_over_loopback() {
    // `examples/orders` (ADR 0123, "A JSON API over a database-like capability", #1793) through
    // the driver of `spec/31 §7` rule 4, on requests that never reach its store, so no network
    // is used: a path that is not `/orders/<id>` is 404, an id that is not a number 400, another
    // method 405 with `allow`; the host stop ends the run with exit code 0.
    for engine in ENGINES {
        let port = free_port();
        let dir = example_copy(
            "orders",
            &["src/api.una", "src/store.una"],
            "127.0.0.1:8081",
            port,
            engine,
        );
        let run = start(&dir, "orders", engine, &[]);
        answers(
            port,
            "orders",
            engine,
            &[
                (
                    "GET",
                    "/nothing",
                    "HTTP/1.1 404 Not Found\r\n",
                    "\r\n\r\nno such resource",
                ),
                (
                    "GET",
                    "/orders/seven",
                    "HTTP/1.1 400 Bad Request\r\n",
                    "\r\n\r\nthe id is not a number",
                ),
                (
                    "DELETE",
                    "/orders/7",
                    "HTTP/1.1 405 Method Not Allowed\r\n",
                    "\r\n\r\n",
                ),
            ],
        );
        run.terminate();
        let (code, lines, stderr) = run.end();
        assert_eq!(code, Some(0), "{engine:?}: {stderr}");
        assert!(lines.is_empty(), "{engine:?}: {lines:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn the_proxy_example_refuses_another_method_over_loopback() {
    // `examples/proxy` (ADR 0123, "A rate-limited proxy", the language form, #1793): a `POST` is
    // 405 with `allow: GET`, answered by the program without a request upstream, so no network
    // is used; the host stop ends `main`'s `for ever`, its `on stop` closes the server, and the
    // run ends with exit code 0.
    for engine in ENGINES {
        let port = free_port();
        let dir = example_copy("proxy", &["src/proxy.una"], "127.0.0.1:8082", port, engine);
        let run = start(&dir, "proxy", engine, &[]);
        answers(
            port,
            "proxy",
            engine,
            &[(
                "POST",
                "/a",
                "HTTP/1.1 405 Method Not Allowed\r\n",
                "\r\n\r\n",
            )],
        );
        run.terminate();
        let (code, lines, stderr) = run.end();
        assert_eq!(code, Some(0), "{engine:?}: {stderr}");
        assert!(lines.is_empty(), "{engine:?}: {lines:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn the_health_example_answers_get_over_loopback() {
    // `examples/health` through the driver of `spec/31 §7` rule 4: `GET /health` is 200 with
    // `ok`, another path 404, and the host stop ends the run with exit code 0.
    for engine in ENGINES {
        let port = free_port();
        let dir = health_example(port, engine);
        let run = start(&dir, "health", engine, &[]);
        for (target, status, body) in [
            ("/health", "HTTP/1.1 200 OK\r\n", "\r\n\r\nok"),
            ("/other", "HTTP/1.1 404 Not Found\r\n", "\r\n\r\n"),
        ] {
            let mut stream = connect(port);
            stream
                .write_all(format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").as_bytes())
                .unwrap();
            let answer = read_reply(&mut stream);
            assert!(
                answer.starts_with(status) && answer.ends_with(body),
                "{engine:?} {target}: {answer:?}"
            );
        }
        run.terminate();
        let (code, lines, stderr) = run.end();
        assert_eq!(code, Some(0), "{engine:?}: {stderr}");
        assert!(lines.is_empty(), "{engine:?}: {lines:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A backend on `127.0.0.1` that accepts every connection and never answers, holding it open, on
/// a thread of its own: its port. It stands for a backend that is slow or unreachable, with no
/// network outside the machine (#1730).
fn hung_backend() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let mut held = Vec::new();
        for stream in listener.incoming() {
            held.extend(stream.ok());
        }
    });
    port
}

/// [`ANSWER`], whose `tasks` statement first starts a task that makes an `Http` call to the
/// backend on port `BACK`, which never answers, and prints `backend done` once the call returned
/// (#1730, the hunt of #1011, H1 repro (b)).
const SLOW_ANSWER: &str = r#"module srv

import std.host (Exchange, HttpServer, Reply)

backend() -> Unit
  uses @http: Http[get]
  uses @console: Console[print]
=
  let back = attempt @http.get("http://127.0.0.1:BACK/", headers: [], key_name: None)
  @console.print("backend done")

answer(exchange: internal Exchange) -> Unit
  uses @server: HttpServer[reply]
=
  let first = when exchange.request.segments.at(index: 0)
    is Some(segment) -> segment
    is None -> ""
  @server.reply(to: exchange.right, reply: Reply(status: 200, headers: [], body: "hello {first}"))
    if error use unit

pub main() -> Unit
  uses @server: HttpServer[next, reply, close]
  uses @http: Http[get]
  uses @console: Console[print]
  diverges
=
  @console.print("serving")
  tasks at most 1000 at once
    start backend()
    for ever
      let next = attempt @server.next()
      when next
        is Ok(exchange) ->
          start answer(exchange)
        is Err(failure) -> unit
    on stop
      @server.close()
  @console.print("stopped")
"#;

/// #1730: in the interpreter, an `Http` call that waits on a backend held the run's one thread,
/// so no `next` delivered another request until the call returned at `--http-timeout`. In a run
/// that serves, the interpreter now runs the call off its thread with the task parked, as native
/// code does: a `GET /fast` sent while another task waits on a backend that never answers is
/// answered at once, in both engines.
#[test]
fn a_waiting_http_call_does_not_stall_the_delivery_of_other_requests() {
    for engine in ENGINES {
        let back = hung_backend();
        let port = free_port();
        let grants = format!(
            "    serve \"http://127.0.0.1:{port}\"\n    http \"http://127.0.0.1:{back}\" get\n"
        );
        let program = SLOW_ANSWER.replace("BACK", &back.to_string());
        let dir = package_granted("live_http_offload", &grants, &program, engine, false);
        let mut run = start(
            &dir,
            "live_http_offload",
            engine,
            &["--http-timeout", "8", "--stop-grace", "2"],
        );
        run.expect("serving");
        // The backend task reaches its `Http` call first.
        std::thread::sleep(Duration::from_millis(300));
        let started = Instant::now();
        let mut fast = connect(port);
        fast.write_all(b"GET /fast HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .unwrap();
        let reply = dateless(&read_reply(&mut fast));
        let took = started.elapsed();
        assert_eq!(
            reply,
            "HTTP/1.1 200 OK\r\nContent-Length: 10\r\ncontent-type: text/plain; charset=utf-8\r\n\r\nhello fast",
            "{engine:?}"
        );
        assert!(
            took < Duration::from_secs(4),
            "{engine:?}: `fast` after {took:?}"
        );
        // The call fails at `--http-timeout`, the task goes on, and the run ends at the host stop.
        run.expect("backend done");
        run.terminate();
        let (code, lines, stderr) = run.end();
        assert_eq!(code, Some(0), "{engine:?}: {stderr}");
        assert_eq!(
            output(&lines),
            ["serving", "backend done", "stopped"],
            "{engine:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A pool of `WORKERS` tasks, each of which loops on `next`, then an `Http` call to the backend
/// on port `BACK`, then answers `200` with `done`: the call is in the body of the `for ever`, so a
/// host stop interrupts it.
const SLOW_POOL: &str = r#"module srv

import std.host (HttpServer, Reply)

worker(n: Int) -> Unit
  uses @server: HttpServer[next, reply]
  uses @http: Http[get]
  diverges
=
  for ever
    let next = attempt @server.next()
    when next
      is Ok(exchange) ->
        let back = attempt @http.get("http://127.0.0.1:BACK/", headers: [], key_name: None)
        @server.reply(to: exchange.right, reply: Reply(status: 200, headers: [], body: "done"))
          if error use unit
      is Err(failure) -> unit

pub main() -> Unit
  uses @server: HttpServer[next, reply, close]
  uses @http: Http[get]
  uses @console: Console[print]
  diverges
=
  @console.print("serving")
  tasks at most 1000 at once
    for n in 1..3
      start worker(n)
  @console.print("stopped")
"#;

/// Runs [`SLOW_POOL`] in `engine`, under `--http-timeout 30`, against a backend
/// that never answers: the run, after it printed `serving`, and a connection that sent one
/// request.
fn slow_pool(name: &str, engine: Engine) -> (Running, TcpStream, PathBuf) {
    let back = hung_backend();
    let port = free_port();
    let grants = format!(
        "    serve \"http://127.0.0.1:{port}\"\n    http \"http://127.0.0.1:{back}\" get\n"
    );
    let program = SLOW_POOL.replace("BACK", &back.to_string());
    let dir = package_granted(name, &grants, &program, engine, false);
    let mut run = start(
        &dir,
        name,
        engine,
        &["--http-timeout", "30", "--stop-grace", "10"],
    );
    run.expect("serving");
    let mut stream = connect(port);
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
        .unwrap();
    (run, stream, dir)
}

/// #1730, the host stop: a call made off the interpreter's thread in the body of a `for ever` is
/// interrupted by the host stop (ADR 0116 rule 12), so the run drains and ends long before
/// `--http-timeout`, in both engines, and no helper thread keeps it alive.
#[test]
fn a_host_stop_interrupts_a_waiting_http_call_in_a_serving_run() {
    for engine in ENGINES {
        let (run, mut stream, dir) = slow_pool("live_http_stop", engine);
        // The request reaches its `Http` call.
        std::thread::sleep(Duration::from_millis(300));
        let started = Instant::now();
        run.terminate();
        let reply = dateless(&read_reply(&mut stream));
        assert!(reply.ends_with("\r\n\r\ndone"), "{engine:?}: {reply:?}");
        let (code, lines, stderr) = run.end();
        let took = started.elapsed();
        assert_eq!(code, Some(0), "{engine:?}: {stderr}");
        assert_eq!(output(&lines), ["serving", "stopped"], "{engine:?}");
        assert!(
            took < Duration::from_secs(10),
            "{engine:?}: ended after {took:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Two started tasks of a run with no `serve:` grant: the first makes an `Http` call to the
/// backend on port `BACK`, which never answers, then prints `slow`; the second prints `fast`.
const UNSERVED: &str = r#"module srv

slow() -> Unit
  uses @http: Http[get]
  uses @console: Console[print]
=
  let back = attempt @http.get("http://127.0.0.1:BACK/", headers: [], key_name: None)
  @console.print("slow")

fast() -> Unit
  uses @console: Console[print]
=
  @console.print("fast")

pub main() -> Unit
  uses @http: Http[get]
  uses @console: Console[print]
=
  tasks at most 2 at once
    start slow()
    start fast()
"#;

/// #1730, the negative: a run without a `serve:` grant keeps the interpreter's reference
/// schedule (`spec/27 §8` rule 2): its `Http` calls stay on the run's thread, so the first task
/// prints `slow` once its call fails at `--http-timeout`, before the second task runs.
#[test]
fn a_run_without_a_serve_grant_keeps_http_on_the_interpreter_thread() {
    let back = hung_backend();
    let grants = format!("    http \"http://127.0.0.1:{back}\" get\n");
    let program = UNSERVED.replace("BACK", &back.to_string());
    let dir = package_granted(
        "live_http_unserved",
        &grants,
        &program,
        Engine::Interpreter,
        false,
    );
    let run = start(
        &dir,
        "live_http_unserved",
        Engine::Interpreter,
        &["--http-timeout", "1"],
    );
    let (code, lines, stderr) = run.end();
    assert_eq!(code, Some(0), "{stderr}");
    assert_eq!(output(&lines), ["slow", "fast"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A `tasks` statement that starts the task of [`SLOW_ANSWER`]'s `backend`, answers one request,
/// then fails, which cancels the task while its `Http` call waits on the backend on port `BACK`,
/// which never answers.
const CANCELLING: &str = r#"module srv

import std.host (HttpServer, Reply)

kind Ended = Gone | Lost

backend() -> Unit
  uses @http: Http[get]
  uses @console: Console[print]
=
  let back = attempt @http.get("http://127.0.0.1:BACK/", headers: [], key_name: None)
  @console.print("backend done")

gone(n: Int) -> Unit
  fails Ended
=
  if n > 0 then fail Gone else unit

cancelling() -> Unit
  uses @server: HttpServer[next, reply]
  uses @http: Http[get]
  uses @console: Console[print]
  fails Ended
=
  tasks at most 2 at once
    start backend()
    let next = attempt @server.next()
    let answered = when next
      is Ok(exchange) ->
        @server.reply(to: exchange.right, reply: Reply(status: 200, headers: [], body: "done"))
          if error use unit
      is Err(failure) -> unit
    gone(1)
      if error pass

pub main() -> Unit
  uses @server: HttpServer[next, reply, close]
  uses @http: Http[get]
  uses @console: Console[print]
=
  @console.print("serving")
  let ended = attempt cancelling()
  @console.print("cancelled")
  @server.close()
"#;

/// #1730, the cancellation: a statement that fails cancels its task whose `Http` call waits on a
/// backend that never answers. Native code interrupts the call at once (ADR 0117, amendment on
/// S4, point 9). In the interpreter, slice 1 does not interrupt a call in flight (#1811): it runs
/// to its own deadline, `--http-timeout 4`, holding its helper and its socket's place, and the
/// cancelled task then stops at its next check point, its result dropped. So the statement, and
/// the run, end by the call's deadline in both engines, and not before it in the interpreter.
#[test]
fn a_cancelled_task_s_waiting_http_call_ends_by_its_deadline_in_a_serving_run() {
    for engine in ENGINES {
        let back = hung_backend();
        let port = free_port();
        let grants = format!(
            "    serve \"http://127.0.0.1:{port}\"\n    http \"http://127.0.0.1:{back}\" get\n"
        );
        let program = CANCELLING.replace("BACK", &back.to_string());
        let dir = package_granted("live_http_cancel", &grants, &program, engine, false);
        let mut run = start(&dir, "live_http_cancel", engine, &["--http-timeout", "4"]);
        run.expect("serving");
        // The backend task reaches its `Http` call first.
        std::thread::sleep(Duration::from_millis(300));
        let started = Instant::now();
        let mut stream = connect(port);
        stream
            .write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .unwrap();
        let reply = dateless(&read_reply(&mut stream));
        assert!(reply.ends_with("\r\n\r\ndone"), "{engine:?}: {reply:?}");
        let (code, lines, stderr) = run.end();
        let took = started.elapsed();
        assert_eq!(code, Some(0), "{engine:?}: {stderr}");
        assert_eq!(output(&lines), ["serving", "cancelled"], "{engine:?}");
        assert!(
            took < Duration::from_secs(10),
            "{engine:?}: ended after {took:?}"
        );
        if engine == Engine::Interpreter {
            assert!(
                took > Duration::from_secs(2),
                "the interpreter interrupted a call in flight: ended after {took:?}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Two started tasks beside the serving loop of [`ANSWER`]: `slow` makes an `Http` call to the
/// backend on port `HUNG`, which never answers, and `quick` one to the backend on port `QUICK`,
/// which answers at once; each prints when its call has returned.
const TWO_CALLS: &str = r#"module srv

import std.host (Exchange, HttpServer, Reply)

slow() -> Unit
  uses @http: Http[get]
  uses @console: Console[print]
=
  let back = attempt @http.get("http://127.0.0.1:HUNG/", headers: [], key_name: None)
  @console.print("slow done")

quick() -> Unit
  uses @http: Http[get]
  uses @console: Console[print]
=
  let back = attempt @http.get("http://127.0.0.1:QUICK/", headers: [], key_name: None)
  @console.print("quick done")

answer(exchange: internal Exchange) -> Unit
  uses @server: HttpServer[reply]
=
  @server.reply(to: exchange.right, reply: Reply(status: 200, headers: [], body: "fast"))
    if error use unit

pub main() -> Unit
  uses @server: HttpServer[next, reply, close]
  uses @http: Http[get]
  uses @console: Console[print]
  diverges
=
  @console.print("serving")
  tasks at most 1000 at once
    start slow()
    start quick()
    for ever
      let next = attempt @server.next()
      when next
        is Ok(exchange) ->
          start answer(exchange)
        is Err(failure) -> unit
    on stop
      @server.close()
  @console.print("stopped")
"#;

/// Runs [`TWO_CALLS`] in `engine`, under `--http-timeout 3`: what it printed, once both calls
/// have returned and the host stop has ended it. A request sent while the calls are in flight
/// is answered at once.
fn two_calls(name: &str, engine: Engine) -> Vec<String> {
    let (hung, quick, port) = (hung_backend(), backend(), free_port());
    let grants = format!(
        "    serve \"http://127.0.0.1:{port}\"\n    http \"http://127.0.0.1:{hung}\" get\n    http \"http://127.0.0.1:{quick}\" get\n"
    );
    let program = TWO_CALLS
        .replace("HUNG", &hung.to_string())
        .replace("QUICK", &quick.to_string());
    let dir = package_granted(name, &grants, &program, engine, false);
    let mut run = start(&dir, name, engine, &["--http-timeout", "3"]);
    run.expect("serving");
    std::thread::sleep(Duration::from_millis(300));
    let started = Instant::now();
    let mut stream = connect(port);
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
        .unwrap();
    let reply = dateless(&read_reply(&mut stream));
    let took = started.elapsed();
    assert!(
        reply.ends_with("\r\n\r\nfast"),
        "{name} ({engine:?}): {reply:?}"
    );
    assert!(
        took < Duration::from_secs(2),
        "{name} ({engine:?}): after {took:?}"
    );
    run.expect("slow done");
    run.expect("quick done");
    run.terminate();
    let (code, lines, stderr) = run.end();
    assert_eq!(code, Some(0), "{name} ({engine:?}): {stderr}");
    let _ = std::fs::remove_dir_all(&dir);
    lines
}

/// #1730 (review L4): two requests in flight at once off the interpreter's thread, each task
/// woken in the order its request returns: the quick call returns first although its task
/// started second, in both engines.
#[test]
fn two_waiting_http_calls_are_in_flight_at_once_in_a_serving_run() {
    for engine in ENGINES {
        let lines = two_calls("live_http_two", engine);
        assert_eq!(
            output(&lines),
            ["serving", "quick done", "slow done", "stopped"],
            "{engine:?}"
        );
    }
}

/// A task beside the serving loop of [`ANSWER`] makes an `Http` call to the backend on port
/// `HUNG`, which never answers; each request's task makes one to the backend on port `QUICK`,
/// which answers at once, and replies with its status.
const PLACES: &str = r#"module srv

import std.host (Exchange, HttpServer, Reply)

slow() -> Unit
  uses @http: Http[get]
=
  let back = attempt @http.get("http://127.0.0.1:HUNG/", headers: [], key_name: None)
  unit

answer(exchange: internal Exchange) -> Unit
  uses @server: HttpServer[reply]
  uses @http: Http[get]
=
  let back = attempt @http.get("http://127.0.0.1:QUICK/", headers: [], key_name: None)
  let body = when back
    is Ok(reply) -> "backend {reply.status}"
    is Err(failure) -> "backend failed"
  @server.reply(to: exchange.right, reply: Reply(status: 200, headers: [], body: body))
    if error use unit

pub main() -> Unit
  uses @server: HttpServer[next, reply, close]
  uses @http: Http[get]
  uses @console: Console[print]
  diverges
=
  @console.print("serving")
  tasks at most 1000 at once
    start slow()
    for ever
      let next = attempt @server.next()
      when next
        is Ok(exchange) ->
          start answer(exchange)
        is Err(failure) -> unit
    on stop
      @server.close()
  @console.print("stopped")
"#;

/// Runs [`PLACES`] in the interpreter with `env`, under `--http-timeout 3`, and sends one
/// request 1.5 s after the run began serving: its reply and how long it took.
fn places_reply(name: &str, env: &[(&str, &str)]) -> (String, Duration) {
    let (hung, quick, port) = (hung_backend(), backend(), free_port());
    let grants = format!(
        "    serve \"http://127.0.0.1:{port}\"\n    http \"http://127.0.0.1:{hung}\" get\n    http \"http://127.0.0.1:{quick}\" get\n"
    );
    let program = PLACES
        .replace("HUNG", &hung.to_string())
        .replace("QUICK", &quick.to_string());
    let engine = Engine::Interpreter;
    let dir = package_granted(name, &grants, &program, engine, false);
    let mut run = start_with(&dir, name, engine, &["--http-timeout", "3"], env);
    run.expect("serving");
    std::thread::sleep(Duration::from_millis(1500));
    let started = Instant::now();
    let mut stream = connect(port);
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
        .unwrap();
    let reply = dateless(&read_reply(&mut stream));
    let took = started.elapsed();
    run.terminate();
    let (code, lines, stderr) = run.end();
    assert_eq!(code, Some(0), "{name}: {stderr}");
    assert_eq!(output(&lines), ["serving", "stopped"], "{name}");
    let _ = std::fs::remove_dir_all(&dir);
    (reply, took)
}

/// #1730: the requests a serving run makes off the interpreter's thread take the places of
/// `spec/27 §2` rule 3, which native code counts with the same rule
/// (`una_http::serve::request_places`). With one place (a test hook of the toolchain's builds),
/// held by a call that waits until `--http-timeout`, a request's call finds none free and runs
/// on the run's thread, as before #1730, and is answered correctly; with the places the
/// descriptor limit gives, it runs off the thread. Waiting for a place is #1813.
#[test]
fn a_request_past_the_socket_places_runs_on_the_interpreter_thread() {
    for (name, env) in [
        ("live_http_places", &[("UNA_TEST_HTTP_PLACES", "1")][..]),
        ("live_http_places_free", &[][..]),
    ] {
        let (reply, took) = places_reply(name, env);
        assert!(reply.ends_with("\r\n\r\nbackend 200"), "{name}: {reply:?}");
        assert!(took < Duration::from_secs(2), "{name}: after {took:?}");
    }
}

/// A task beside the serving loop of [`ANSWER`] that makes 20 `Http` calls in a row to port
/// `REFUSED`, where nothing listens, then prints `refused done`.
const REFUSED: &str = r#"module srv

import std.host (Exchange, HttpServer, Reply)

refused() -> Unit
  uses @http: Http[get]
  uses @console: Console[print]
=
  for n in 1..21
    let back = attempt @http.get("http://127.0.0.1:REFUSED/", headers: [], key_name: None)
    unit
  @console.print("refused done")

answer(exchange: internal Exchange) -> Unit
  uses @server: HttpServer[reply]
=
  @server.reply(to: exchange.right, reply: Reply(status: 200, headers: [], body: "fast"))
    if error use unit

pub main() -> Unit
  uses @server: HttpServer[next, reply, close]
  uses @http: Http[get]
  uses @console: Console[print]
  diverges
=
  @console.print("serving")
  tasks at most 1000 at once
    start refused()
    for ever
      let next = attempt @server.next()
      when next
        is Ok(exchange) ->
          start answer(exchange)
        is Err(failure) -> unit
    on stop
      @server.close()
  @console.print("stopped")
"#;

/// #1730 (review L0): a request refused at once can return before its task parks; the task
/// takes its own landing back, so no later wake reaches it out of turn, and the run serves and
/// ends as before, in both engines.
#[test]
fn requests_refused_at_once_off_the_interpreter_thread_leave_no_stale_wake() {
    for engine in ENGINES {
        let (refused, port) = (free_port(), free_port());
        let grants = format!(
            "    serve \"http://127.0.0.1:{port}\"\n    http \"http://127.0.0.1:{refused}\" get\n"
        );
        let program = REFUSED.replace("REFUSED", &refused.to_string());
        let dir = package_granted("live_http_refused", &grants, &program, engine, false);
        let mut run = start(&dir, "live_http_refused", engine, &[]);
        run.expect("serving");
        run.expect("refused done");
        let mut stream = connect(port);
        stream
            .write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .unwrap();
        let reply = dateless(&read_reply(&mut stream));
        assert!(reply.ends_with("\r\n\r\nfast"), "{engine:?}: {reply:?}");
        run.terminate();
        let (code, lines, stderr) = run.end();
        assert_eq!(code, Some(0), "{engine:?}: {stderr}");
        assert_eq!(
            output(&lines),
            ["serving", "refused done", "stopped"],
            "{engine:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A `within` of 300 ms around a `tasks` statement whose started task makes an `Http` call to
/// the backend on port `HUNG`, which never answers, in a program that serves.
const WITHIN_CUT: &str = r#"module srv

import std.host (HttpServer)
import std.time (millisecond)

backend() -> Unit
  uses @http: Http[get]
=
  let back = attempt @http.get("http://127.0.0.1:HUNG/", headers: [], key_name: None)
  unit

group() -> Unit
  uses @http: Http[get]
=
  tasks at most 2 at once
    start backend()

pub main() -> Unit
  uses @server: HttpServer[next, reply, close]
  uses @http: Http[get]
  uses @console: Console[print]
=
  let cut = attempt group() within 300 * millisecond
  @console.print("done")
  @server.close()
"#;

/// #1730: a `within` around a `tasks` statement whose started task waits in an `Http` call. The
/// call off the interpreter's thread took the `within`'s deadline as its own when it began, so it
/// ends at that deadline, as the statement does, long before `--http-timeout`, in both engines.
/// This shows when the run ends, not which failure the call had: that is `internal`, redacted in
/// the trace, and the cut task stops at its next check point.
#[test]
fn a_within_cut_of_a_tasks_statement_ends_its_waiting_request_at_the_deadline() {
    for engine in ENGINES {
        let (hung, port) = (hung_backend(), free_port());
        let grants = format!(
            "    serve \"http://127.0.0.1:{port}\"\n    http \"http://127.0.0.1:{hung}\" get\n"
        );
        let program = WITHIN_CUT.replace("HUNG", &hung.to_string());
        let dir = package_granted("live_http_cut", &grants, &program, engine, false);
        let started = Instant::now();
        let run = start(&dir, "live_http_cut", engine, &["--http-timeout", "20"]);
        let (code, lines, stderr) = run.end();
        let took = started.elapsed();
        assert_eq!(code, Some(0), "{engine:?}: {stderr}");
        assert_eq!(output(&lines), ["done"], "{engine:?}");
        assert!(
            took < Duration::from_secs(8),
            "{engine:?}: ended after {took:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// [`UNSERVED`], in a program that serves: `main` closes its server once its tasks have ended.
const SCRIPTED: &str = r#"module srv

import std.host (HttpServer)

slow() -> Unit
  uses @http: Http[get]
  uses @console: Console[print]
=
  let back = attempt @http.get("http://127.0.0.1:BACK/", headers: [], key_name: None)
  @console.print("slow")

fast() -> Unit
  uses @console: Console[print]
=
  @console.print("fast")

pub main() -> Unit
  uses @server: HttpServer[next, reply, close]
  uses @http: Http[get]
  uses @console: Console[print]
=
  tasks at most 2 at once
    start slow()
    start fast()
  @server.close()
"#;

/// #1730 (review L3): the scripted engine of `--serve-script` keeps the interpreter's
/// reference schedule: its `Http` calls stay on the run's thread, so the first task prints
/// `slow` once its call fails at `--http-timeout`, before the second task runs.
#[test]
fn the_scripted_engine_keeps_http_on_the_interpreter_thread() {
    let hung = hung_backend();
    let grants =
        format!("    serve \"http://127.0.0.1:8080\"\n    http \"http://127.0.0.1:{hung}\" get\n");
    let program = SCRIPTED.replace("BACK", &hung.to_string());
    let dir = package_granted(
        "live_http_scripted",
        &grants,
        &program,
        Engine::Interpreter,
        false,
    );
    let script = dir.join("script.jsonl");
    std::fs::write(&script, "").unwrap();
    let ran = Command::new(hooked_una())
        .env("HOME", env!("CARGO_TARGET_TMPDIR"))
        .env("NO_COLOR", "1")
        .env("UNA_TEST_RUN_SERVER", "1")
        .args([
            "run",
            ".",
            "--virtual-time",
            "--http-timeout",
            "1",
            "--serve-script",
        ])
        .arg(&script)
        .arg("--serve-out")
        .arg(dir.join("out.jsonl"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&ran.stdout);
    assert_eq!(ran.status.code(), Some(0), "{ran:?}");
    assert_eq!(stdout.lines().collect::<Vec<_>>(), ["slow", "fast"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Beside the serving loop of [`ANSWER`], `slow` makes an `Http` call to the backend on port
/// `HUNG`, which never answers, and `bad` one to port `QUICK` whose header value comes from the
/// environment.
const BAD_HEADER: &str = r#"module srv

import std.host (Exchange, HttpServer, Reply)

slow() -> Unit
  uses @http: Http[get]
=
  let back = attempt @http.get("http://127.0.0.1:HUNG/", headers: [], key_name: None)
  unit

bad() -> Unit
  uses @http: Http[get]
  uses @env: Env[get]
  uses @console: Console[print]
=
  let value = @env.get("UNA_TEST_HEADER")
    if none use "fine"
  let headers = [Header(name: "X-A", value: value)]
  let r = attempt @http.get("http://127.0.0.1:QUICK/", headers: headers, key_name: None)
  @console.print("after")

answer(exchange: internal Exchange) -> Unit
  uses @server: HttpServer[reply]
=
  @server.reply(to: exchange.right, reply: Reply(status: 200, headers: [], body: "fast"))
    if error use unit

pub main() -> Unit
  uses @server: HttpServer[next, reply, close]
  uses @http: Http[get]
  uses @env: Env[get]
  uses @console: Console[print]
  diverges
=
  @console.print("serving")
  tasks at most 1000 at once
    start slow()
    start bad()
    for ever
      let next = attempt @server.next()
      when next
        is Ok(exchange) ->
          start answer(exchange)
        is Err(failure) -> unit
    on stop
      @server.close()
  @console.print("stopped")
"#;

/// #1730: a header value with a control character aborts the run with U6004 at the operation
/// (`spec/24 §1`): such a request takes no place, and the check of the run's thread aborts it,
/// here while the one place is held by a call that waits on a backend that never answers. The
/// abort does not interrupt that call (#1811): the run ends once it has failed at
/// `--http-timeout 4`.
#[test]
fn a_bad_header_value_aborts_the_run_with_u6004_in_a_serving_run() {
    let (hung, quick, port) = (hung_backend(), backend(), free_port());
    let grants = format!(
        "    env\n    serve \"http://127.0.0.1:{port}\"\n    http \"http://127.0.0.1:{hung}\" get\n    http \"http://127.0.0.1:{quick}\" get\n"
    );
    let program = BAD_HEADER
        .replace("HUNG", &hung.to_string())
        .replace("QUICK", &quick.to_string());
    let engine = Engine::Interpreter;
    let dir = package_granted("live_http_bad_header", &grants, &program, engine, false);
    let started = Instant::now();
    let run = start_with(
        &dir,
        "live_http_bad_header",
        engine,
        &["--http-timeout", "4"],
        &[
            ("UNA_TEST_HTTP_PLACES", "1"),
            ("UNA_TEST_HEADER", "a\r\nInjected: 1"),
        ],
    );
    let (code, lines, stderr) = run.end();
    let took = started.elapsed();
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stderr.contains("[U6004]"), "{stderr}");
    assert_eq!(output(&lines), ["serving"]);
    assert!(took < Duration::from_secs(15), "ended after {took:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A server whose every request calls a policy, by its path: for `/slow` the `via` counts as
/// good as for ever, for `/ask` it starts a task that asks the backend on port `BACK`, which
/// never answers, and any other is answered at once.
const POLICY_RELEASE: &str = r#"trusted module release

import std.host (Http)

pub policy known
  from internal Text
  to Bool
  via decide
  purpose "a test"
  owner tests

count(n: Int) -> Int
=
  var t = 0
  for i in 0..<n
    t = if t > 1000 then 0 else t + 1
  t

ask(n: Int) -> Unit
  uses @http: Http[get]
=
  const r = attempt @http.get("http://127.0.0.1:BACK/", headers: [], key_name: None)
  unit

decide(path: internal Text) -> Bool
  uses @http: Http[get]
=
  const t = if path == "slow" then count(100000000000) else 0
  if path == "ask"
    tasks
      start ask(1)
  t == 0
"#;

/// The `srv` module of [`POLICY_RELEASE`]. Its `tasks` statement holds a task when it calls the
/// policy.
const POLICY_SERVER: &str = r#"module srv

import release (known)
import std.host (Console, Http, Reply, Request)

note(n: internal Int) -> Unit = unit

pub handle(request: internal Request) -> internal Reply
  uses @http: Http[get]
  uses @console: Console[print]
=
  @console.print("handling")
  const path = when request.segments.at(index: 0)
    is Some(segment) -> segment
    is None -> ""
  var ok = false
  tasks
    if path != ""
      start note(1)
    ok = known(path)
  Reply(status: 200, headers: [], body: if ok then "yes" else "no")
"#;

/// The package of [`POLICY_RELEASE`] and [`POLICY_SERVER`] in edition `0.5`, on `port`, with
/// the backend on port `back`, built for native code.
fn policy_server(name: &str, port: u16, back: u16, engine: Engine) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "una-serve-live-{name}-{engine:?}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let manifest = format!(
        "ita {name}\n  version 0.1.0\n  edition 0.5\n\ntrusted\n  release\n\nrun\n  grants\n    console\n    serve \"http://127.0.0.1:{port}\"\n    http \"http://127.0.0.1:{back}\" get\n\nserve\n  module srv\n"
    );
    let release = POLICY_RELEASE.replace("BACK", &back.to_string());
    for (path, text) in [
        ("ita.una", manifest.as_str()),
        ("src/release.una", release.as_str()),
        ("src/srv.una", POLICY_SERVER),
    ] {
        std::fs::write(dir.join(path), text).unwrap();
    }
    let commands: &[&[&str]] = if engine == Engine::Native {
        runtime();
        &[&["ita", "lock"], &["build", "."]]
    } else {
        &[&["ita", "lock"]]
    };
    for args in commands {
        let out = Command::new(pinned_una::una_with_runtime())
            .env("HOME", env!("CARGO_TARGET_TMPDIR"))
            .env("NO_COLOR", "1")
            .args(*args)
            .current_dir(&dir)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0), "{name}: {out:?}");
    }
    dir
}

/// Sends `GET /<path>` to `port` on a connection of its own.
fn get(port: u16, path: &str) -> TcpStream {
    let mut stream = connect(port);
    stream
        .write_all(format!("GET /{path} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").as_bytes())
        .unwrap();
    stream
}

/// A policy whose `via` compares a `secret` key with the request's target: when they are equal it
/// makes a chain of twenty calls, `CHAIN`, and its answer is the same either way.
const KEYED_RELEASE: &str = r#"trusted module release

const pin: secret Text = "KEY"

pub policy known
  from internal Text
  to Bool
  via decide
  purpose "a test"
  owner tests

decide(guess: internal Text) -> Bool
=
  const r = if pin == guess then c0(1) else 0
  true
CHAIN"#;

/// A server of one request, whose task calls the policy of [`KEYED_RELEASE`] and replies `200`.
/// `accept` holds the `start`, two calls below the start of the run: the task's longest chain is
/// 22 frames, `answer`, `decide` and the twenty calls, and 24 counted from the start of the run.
const KEYED_SERVER: &str = r#"module srv

import release (known)
import std.host (Exchange, HttpServer, Reply)

answer(exchange: internal Exchange) -> Unit
  uses @server: HttpServer[reply]
=
  const d = known(exchange.request.target)
  @server.reply(to: exchange.right, reply: Reply(status: 200, headers: [], body: "ok"))
    if error use unit

accept() -> Unit
  uses @server: HttpServer[next, reply]
=
  tasks
    const next = attempt @server.next()
    when next
      is Ok(exchange) ->
        start answer(exchange)
      is Err(failure) -> unit

serve_all() -> Unit
  uses @server: HttpServer[next, reply]
=
  accept()

pub main() -> Unit
  uses @server: HttpServer[next, reply]
=
  serve_all()
"#;

/// The package of [`KEYED_RELEASE`], whose secret is `key`, and [`KEYED_SERVER`], in edition
/// `0.5` on `port`, built for native code.
fn keyed_server(name: &str, key: &str, port: u16, engine: Engine) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "una-serve-live-{name}-{engine:?}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let manifest = format!(
        "ita {name}\n  version 0.1.0\n  edition 0.5\n\ntrusted\n  release\n\nrun\n  entry srv\n  grants\n    serve \"http://127.0.0.1:{port}\"\n"
    );
    let mut chain = String::new();
    for i in 1..20 {
        chain.push_str(&format!("\nc{}(n: Int) -> Int = c{i}(n) + 1\n", i - 1));
    }
    chain.push_str("\nc19(n: Int) -> Int = n\n");
    let release = KEYED_RELEASE.replace("KEY", key).replace("CHAIN", &chain);
    for (path, text) in [
        ("ita.una", manifest.as_str()),
        ("src/release.una", release.as_str()),
        ("src/srv.una", KEYED_SERVER),
    ] {
        std::fs::write(dir.join(path), text).unwrap();
    }
    let commands: &[&[&str]] = if engine == Engine::Native {
        runtime();
        &[&["ita", "lock"], &["build", "."]]
    } else {
        &[&["ita", "lock"]]
    };
    for args in commands {
        let out = Command::new(pinned_una::una_with_runtime())
            .env("HOME", env!("CARGO_TARGET_TMPDIR"))
            .env("NO_COLOR", "1")
            .args(*args)
            .current_dir(&dir)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0), "{name}: {out:?}");
    }
    dir
}

/// What a run of a server of one request shows outside: the status that a peer reads for a
/// request of `/a`, `None` when the run ends before it listens; the exit code; and the standard
/// error, with the port written as `PORT`.
fn seen_outside(mut run: Running, port: u16) -> (Option<String>, Option<i32>, String) {
    let started = Instant::now();
    let stream = loop {
        if let Ok(stream) = TcpStream::connect(("127.0.0.1", port)) {
            break Some(stream);
        }
        if run.child.try_wait().unwrap().is_some() {
            break None;
        }
        assert!(started.elapsed() < HANG, "{}: it never listens", run.what);
        std::thread::sleep(Duration::from_millis(10));
    };
    let status = stream.map(|mut stream| {
        stream
            .set_read_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        stream
            .write_all(b"GET /a HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .unwrap();
        let reply = read_reply(&mut stream);
        reply.split(' ').nth(1).unwrap_or_default().to_owned()
    });
    let (code, _, stderr) = run.end();
    (status, code, stderr.replace(&port.to_string(), "PORT"))
}

#[test]
fn a_status_near_the_depth_limit_does_not_follow_a_secret() {
    // `spec/27 §3`: a request's task that ran past `--max-depth` would end alone, and the host
    // would answer `500` in place of the program's `200`. Here a secret chooses how deep the task
    // goes, 22 frames below its `start` or 2, and the peer names the target it is compared with.
    // At 22 and 23 the limit covers the task's own chain but not the calls above the `start`: the
    // run is refused before it listens, whatever the secret. From 24 on both secrets give `200`.
    let name = "live_keyed";
    for engine in ENGINES {
        for (depth, refused) in [("22", true), ("23", true), ("24", false)] {
            let [equal, other] = ["/a", "/b"].map(|key| {
                let port = free_port();
                let dir = keyed_server(name, key, port, engine);
                let run = start(&dir, name, engine, &["--max-depth", depth]);
                let seen = seen_outside(run, port);
                let _ = std::fs::remove_dir_all(&dir);
                seen
            });
            assert_eq!(equal, other, "{engine:?} at {depth}: the secret shows");
            let (status, code, stderr) = equal;
            if refused {
                assert_eq!(
                    (status, code),
                    (None, Some(2)),
                    "{engine:?} at {depth}: {stderr}"
                );
                assert_eq!(
                    stderr,
                    format!(
                        "error: --max-depth {depth} is below 24, the deepest chain of calls that a started task of this program can make, counted from the start of the run\n"
                    ),
                    "{engine:?}"
                );
            } else {
                assert_eq!(
                    (status.as_deref(), code),
                    (Some("200"), Some(0)),
                    "{engine:?} at {depth}: {stderr}"
                );
            }
        }
    }
}

#[test]
fn policy_calls_that_work_long_keep_no_other_request_waiting_and_end_at_the_hard_stop() {
    // `spec/27 §8` rule 2: in a run with live peers a policy call gives way after 10 ms, so
    // three that never end take turns with a request that does. The hard stop ends them.
    for engine in ENGINES {
        let port = free_port();
        let dir = policy_server("live_policy_long", port, hung_backend(), engine);
        let mut run = start(&dir, "live_policy_long", engine, &["--stop-grace", "1"]);
        let mut slow = Vec::new();
        for _ in 0..3 {
            slow.push(get(port, "slow"));
            run.expect("handling");
        }
        for _ in 0..3 {
            let started = Instant::now();
            let reply = dateless(&read_reply(&mut get(port, "fast")));
            let took = started.elapsed();
            assert!(reply.starts_with("HTTP/1.1 200 "), "{engine:?}: {reply}");
            assert!(reply.ends_with("yes"), "{engine:?}: {reply}");
            assert!(
                took < Duration::from_secs(5),
                "{engine:?}: `fast` after {took:?}"
            );
        }
        run.terminate();
        for stream in &mut slow {
            let answer = read_to_close(stream);
            assert!(answer.starts_with("HTTP/1.1 503 "), "{engine:?}: {answer}");
        }
        let (code, _, stderr) = run.end();
        assert_eq!(code, Some(1), "{engine:?}: {stderr}");
        assert!(stderr.contains("[U6007]"), "{engine:?}: {stderr}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_policy_call_whose_task_waits_for_a_backend_keeps_no_other_request_waiting() {
    // The request of a `via`, or of a task that it started, parks the task as any other does.
    for engine in ENGINES {
        let port = free_port();
        let dir = policy_server("live_policy_ask", port, hung_backend(), engine);
        let mut run = start(
            &dir,
            "live_policy_ask",
            engine,
            &["--http-timeout", "8", "--stop-grace", "10"],
        );
        let mut asks = get(port, "ask");
        run.expect("handling");
        // The policy's task reaches its request first.
        std::thread::sleep(Duration::from_millis(300));
        let started = Instant::now();
        let reply = dateless(&read_reply(&mut get(port, "fast")));
        let took = started.elapsed();
        assert!(reply.ends_with("yes"), "{engine:?}: {reply}");
        assert!(
            took < Duration::from_secs(4),
            "{engine:?}: `fast` after {took:?}"
        );
        // The backend's silence ends at `--http-timeout`, and the call goes on to its answer.
        let reply = dateless(&read_reply(&mut asks));
        assert!(reply.ends_with("yes"), "{engine:?}: {reply}");
        run.terminate();
        let (code, _, stderr) = run.end();
        assert_eq!(code, Some(0), "{engine:?}: {stderr}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
