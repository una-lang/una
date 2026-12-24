//! Scripted sessions run in process (ADR 0150): lines in, lines out compared as JSON, over
//! commands that return fixed outcomes. No test waits for a time to pass but the one of the call
//! limit: a command that has to run while messages come blocks until it is cancelled.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

use std::io::{BufRead, BufReader, Cursor, Read};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use una_mcp::{
    Call, Commands, Ended, LogForm, MAX_VALUES, MAX_WAITING, Outcome, Root, Settings, Status, Tier,
    serve,
};

/// Commands with fixed outcomes. `explain` chooses by its code: `BLOCK` runs until it is
/// cancelled.
#[derive(Default)]
struct Fake {
    calls: Mutex<Vec<Call>>,
    /// Told when a blocking call starts.
    started: Option<Mutex<mpsc::Sender<()>>>,
    /// Holds a `LATE_WROTE` call, once it is cancelled, until the other end is dropped.
    release: Option<Mutex<mpsc::Receiver<()>>>,
    running: AtomicUsize,
}

const DOCUMENT: &str = r#"{"schema":"una.explain/1","text":"\u202e ok"}"#;

fn outcome(status: Status, stdout: &str, stderr: &str) -> Outcome {
    Outcome {
        status,
        stdout: stdout.as_bytes().to_vec(),
        stderr: stderr.as_bytes().to_vec(),
        refusal: None,
        wrote: false,
    }
}

impl Commands for Fake {
    fn run(&self, call: &Call, cancel: &Arc<AtomicBool>) -> Outcome {
        assert_eq!(self.running.fetch_add(1, Ordering::SeqCst), 0, "one call");
        self.calls.lock().unwrap().push(call.clone());
        let ended = match call {
            Call::Explain { code } => match code.as_str() {
                "BLOCK" | "BLOCK_WROTE" => {
                    if let Some(started) = &self.started {
                        started.lock().unwrap().send(()).unwrap();
                    }
                    while !cancel.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    let mut partial = outcome(Status::Errors, "{\"schema\":\"partial\"}\n", "");
                    partial.wrote = code == "BLOCK_WROTE";
                    partial
                }
                "LATE_WROTE" => {
                    while !cancel.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    if let Some(started) = &self.started {
                        started.lock().unwrap().send(()).unwrap();
                    }
                    if let Some(release) = &self.release {
                        let _ = release.lock().unwrap().recv();
                    }
                    let mut late = outcome(Status::Usage, "", "error: cancelled\n");
                    late.wrote = true;
                    late
                }
                "ERRORS" => outcome(Status::Errors, &format!("{DOCUMENT}\n"), ""),
                "USAGE" => outcome(Status::Usage, "", "error: no such code\n"),
                "CONFINED" => Outcome {
                    refusal: Some("outside-root"),
                    ..outcome(Status::Usage, "", "error: a link leads outside\n")
                },
                "INTERNAL" => outcome(Status::Internal, "{\"schema\":\"u8001\"}\n", "panicked\n"),
                "EMPTY" => outcome(Status::Success, "", ""),
                "PANIC" => panic!("a command that panics"),
                _ => outcome(Status::Success, &format!("{DOCUMENT}\n"), ""),
            },
            _ => outcome(Status::Success, &format!("{DOCUMENT}\n"), ""),
        };
        self.running.fetch_sub(1, Ordering::SeqCst);
        ended
    }

    fn stack_bytes(&self) -> Option<usize> {
        None
    }
}

/// The root of this file's tests, with a package directory and a link out of it. Tests may run
/// at the same time, each in a process of its own, so another one may have made either first.
fn root() -> Root {
    let base = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("una-mcp-session");
    let dir = base.join("root");
    std::fs::create_dir_all(dir.join("pkg")).unwrap();
    #[cfg(unix)]
    {
        let link = dir.join("out");
        match std::os::unix::fs::symlink("..", &link) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            made => made.unwrap(),
        }
        assert_eq!(std::fs::read_link(&link).unwrap(), PathBuf::from(".."));
    }
    Root::open(&dir, None).unwrap()
}

fn settings() -> Settings {
    Settings {
        root: root(),
        version: "1.2.3".to_owned(),
        form: LogForm::Json,
        call_limit: Duration::from_secs(600),
    }
}

/// Input that hands out its lines one step at a time: each `Step::Wait` holds the reader until
/// the command says that it started, so the order of a session never depends on time.
struct Script {
    steps: std::vec::IntoIter<Step>,
    started: mpsc::Receiver<()>,
    current: Cursor<Vec<u8>>,
    /// Until when the step that runs sends `ping`s.
    flood: Option<Instant>,
}

impl Script {
    fn new(steps: Vec<Step>, started: mpsc::Receiver<()>) -> Script {
        Script {
            steps: steps.into_iter(),
            started,
            current: Cursor::new(Vec::new()),
            flood: None,
        }
    }
}

enum Step {
    Line(String),
    /// Waits for a blocking call to start.
    Wait,
    /// Sends one `ping` after another for this long.
    Flood(Duration),
    /// Keeps the input open until this end is dropped or told.
    Hold(mpsc::Receiver<()>),
}

impl Read for Script {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        loop {
            let read = self.current.read(buffer)?;
            if read > 0 {
                return Ok(read);
            }
            if self.flood.is_some_and(|until| Instant::now() < until) {
                let ping = json!({ "jsonrpc": "2.0", "id": "flood", "method": "ping" });
                self.current = Cursor::new(format!("{ping}\n").into_bytes());
                continue;
            }
            match self.steps.next() {
                None => return Ok(0),
                Some(Step::Flood(long)) => self.flood = Instant::now().checked_add(long),
                Some(Step::Line(line)) => self.current = Cursor::new(line.into_bytes()),
                Some(Step::Wait) => self.started.recv().unwrap(),
                Some(Step::Hold(until)) => {
                    let _ = until.recv();
                }
            }
        }
    }
}

struct Ran {
    ended: Ended,
    responses: Vec<Value>,
    lines: Vec<String>,
    log: String,
    calls: Vec<Call>,
}

fn run_with(steps: Vec<Step>, settings: &Settings) -> Ran {
    let (sender, started) = mpsc::channel();
    let fake = Fake {
        started: Some(Mutex::new(sender)),
        ..Fake::default()
    };
    let input: Box<dyn BufRead + Send> = Box::new(BufReader::new(Script::new(steps, started)));
    let (mut output, mut log) = (Vec::new(), Vec::new());
    let ended = serve(input, &mut output, &mut log, &fake, settings).unwrap();
    let output = String::from_utf8(output).unwrap();
    assert!(output.is_empty() || output.ends_with('\n'));
    let lines: Vec<String> = output.lines().map(str::to_owned).collect();
    Ran {
        ended,
        responses: lines
            .iter()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect(),
        lines,
        log: String::from_utf8(log).unwrap(),
        calls: fake.calls.into_inner().unwrap(),
    }
}

fn line(message: &Value) -> Step {
    Step::Line(format!("{message}\n"))
}

/// Output that tells how many lines were written, to end a session after its last response.
struct Counted {
    bytes: Vec<u8>,
    lines: usize,
    until: usize,
    done: Option<mpsc::Sender<()>>,
}

impl std::io::Write for Counted {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        self.bytes.extend_from_slice(buffer);
        self.lines += buffer.iter().filter(|&&byte| byte == b'\n').count();
        if self.lines >= self.until {
            self.done = None;
        }
        Ok(buffer.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Runs `messages`, and closes the input once `expected` responses were written, so that no
/// call is cut by the end of the session.
fn answered(messages: &[Value], expected: usize) -> Ran {
    let (done, hold) = mpsc::channel();
    let (sender, started) = mpsc::channel();
    let fake = Fake {
        started: Some(Mutex::new(sender)),
        ..Fake::default()
    };
    let mut steps: Vec<Step> = messages.iter().map(line).collect();
    steps.push(Step::Hold(hold));
    let input = Box::new(BufReader::new(Script::new(steps, started)));
    let mut output = Counted {
        bytes: Vec::new(),
        lines: 0,
        until: expected,
        done: Some(done),
    };
    let mut log = Vec::new();
    let ended = serve(input, &mut output, &mut log, &fake, &settings()).unwrap();
    let text = String::from_utf8(output.bytes).unwrap();
    let lines: Vec<String> = text.lines().map(str::to_owned).collect();
    assert_eq!(lines.len(), expected, "{text}");
    Ran {
        ended,
        responses: lines
            .iter()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect(),
        lines,
        log: String::from_utf8(log).unwrap(),
        calls: fake.calls.into_inner().unwrap(),
    }
}

/// The `_meta` of a request of the current revision.
fn meta() -> Value {
    json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {},
    })
}

fn call(id: impl Into<Value>, tool: &str, arguments: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id.into(),
        "method": "tools/call",
        "params": { "_meta": meta(), "name": tool, "arguments": arguments },
    })
}

fn explain(id: impl Into<Value>, code: &str) -> Value {
    call(id, "explain", json!({ "code": code }))
}

fn initialize(version: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": "init",
        "method": "initialize",
        "params": {
            "protocolVersion": version,
            "capabilities": { "roots": {} },
            "clientInfo": { "name": "test", "version": "0" },
        },
    })
}

fn code(response: &Value) -> i64 {
    response["error"]["code"].as_i64().unwrap()
}

#[test]
fn a_session_of_the_current_revision() {
    let ran = answered(
        &[
            json!({ "jsonrpc": "2.0", "id": 1, "method": "ping", "params": { "_meta": meta() } }),
            json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": { "_meta": meta() } }),
            call(3, "check", json!({ "path": "pkg", "tier": 0 })),
        ],
        3,
    );
    assert_eq!(ran.ended, Ended::Normally { dropped: 0 });
    assert_eq!(ran.log, "");
    let info =
        json!({ "io.modelcontextprotocol/serverInfo": { "name": "una", "version": "1.2.3" } });
    assert_eq!(
        ran.responses[0],
        json!({ "jsonrpc": "2.0", "id": 1, "result": { "resultType": "complete", "_meta": info } })
    );
    let list = &ran.responses[1]["result"];
    assert_eq!(list["tools"].as_array().unwrap().len(), 5);
    assert!(list["ttlMs"].is_u64());
    assert!(list["cacheScope"].is_string());
    assert_eq!(
        ran.responses[2]["result"],
        json!({
            "content": [{ "type": "text", "text": DOCUMENT }],
            "structuredContent": serde_json::from_str::<Value>(DOCUMENT).unwrap(),
            "isError": false,
            "resultType": "complete",
            "_meta": info,
        })
    );
    // The document's own bytes, its escapes included.
    assert!(ran.lines[2].contains(&format!("\"structuredContent\":{DOCUMENT}")));
    assert_eq!(
        ran.calls,
        [Call::Check {
            path: "pkg".to_owned(),
            tier: Tier::Zero,
        }]
    );
}

#[test]
fn a_session_of_the_legacy_revision() {
    let ran = answered(
        &[
            json!({ "jsonrpc": "2.0", "id": 0, "method": "ping" }),
            json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
            initialize("2025-11-25"),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
            json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
            json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "version" } }),
        ],
        5,
    );
    assert_eq!(
        ran.responses[0],
        json!({ "jsonrpc": "2.0", "id": 0, "result": {} })
    );
    // Before `initialize`, a request has to name its revision.
    assert_eq!(code(&ran.responses[1]), -32602);
    let started = &ran.responses[2]["result"];
    assert_eq!(started["protocolVersion"], "2025-11-25");
    assert_eq!(
        started["capabilities"],
        json!({ "tools": { "listChanged": false } })
    );
    assert_eq!(
        started["serverInfo"],
        json!({ "name": "una", "version": "1.2.3" })
    );
    let list = ran.responses[3]["result"].as_object().unwrap();
    assert_eq!(list.keys().collect::<Vec<_>>(), ["tools"]);
    assert_eq!(ran.responses[4]["result"]["isError"], false);
    assert_eq!(ran.calls, [Call::Version]);
}

#[test]
fn an_unsupported_revision_is_told_the_supported_ones() {
    let named = |version: Value, method: &str| {
        json!({
            "jsonrpc": "2.0", "id": 1, "method": method,
            "params": { "_meta": {
                "io.modelcontextprotocol/protocolVersion": version,
                "io.modelcontextprotocol/clientCapabilities": {},
            } },
        })
    };
    let ran = answered(
        &[
            named(json!("2099-01-01"), "tools/list"),
            named(json!("2099-01-01"), "server/discover"),
            initialize("2025-06-18"),
            // The current revision has no `initialize`.
            initialize("2026-07-28"),
            named(json!(1), "tools/list"),
        ],
        5,
    );
    for (at, requested) in [(0, "2099-01-01"), (1, "2099-01-01"), (2, "2025-06-18")] {
        assert_eq!(code(&ran.responses[at]), -32022);
        assert_eq!(
            ran.responses[at]["error"]["data"],
            json!({ "supported": ["2026-07-28", "2025-11-25"], "requested": requested })
        );
    }
    assert_eq!(code(&ran.responses[3]), -32601);
    assert_eq!(code(&ran.responses[4]), -32602);
}

/// Rule 1.2: the answer of `server/discover` is fixed for a release, whatever the session, and
/// only the current revision has the method.
#[test]
fn a_server_tells_what_it_serves() {
    let discover = |id: u64, params: Value| json!({ "jsonrpc": "2.0", "id": id, "method": "server/discover", "params": params });
    let ran = answered(
        &[
            discover(1, json!({ "_meta": meta() })),
            // Without a revision, before `initialize` and after it, which agrees on the legacy one.
            discover(2, json!({})),
            initialize("2025-11-25"),
            discover(3, json!({})),
            discover(1, json!({ "_meta": meta() })),
        ],
        5,
    );
    let mut result = ran.responses[0]["result"].clone();
    let instructions = result["instructions"].take();
    assert_eq!(
        instructions, ran.responses[2]["result"]["instructions"],
        "the instructions of `initialize`"
    );
    assert!(instructions.as_str().unwrap().contains("write: true"));
    assert_eq!(
        result,
        json!({
            "resultType": "complete",
            "supportedVersions": ["2026-07-28", "2025-11-25"],
            "capabilities": { "tools": { "listChanged": false } },
            "instructions": null,
            "ttlMs": 0,
            "cacheScope": "private",
            "_meta": {
                "io.modelcontextprotocol/serverInfo": { "name": "una", "version": "1.2.3" },
            },
        })
    );
    assert_eq!(code(&ran.responses[1]), -32602);
    assert_eq!(code(&ran.responses[3]), -32601);
    assert_eq!(ran.lines[4], ran.lines[0]);
    assert!(ran.calls.is_empty());
}

#[test]
fn messages_that_are_not_requests_are_refused_or_ignored() {
    let ran = answered(
        &[
            json!([{ "jsonrpc": "2.0", "id": 1, "method": "ping" }]),
            json!(1),
            json!({ "jsonrpc": "1.0", "id": 2, "method": "ping" }),
            json!({ "jsonrpc": "2.0", "id": 3 }),
            json!({ "jsonrpc": "2.0", "id": null, "method": "ping" }),
            json!({ "jsonrpc": "2.0", "id": 4, "method": "ping", "params": [] }),
            json!({ "jsonrpc": "2.0", "id": 5, "method": "resources/list" }),
            // Without an id nothing runs and nothing is answered; a response is ignored.
            json!({ "jsonrpc": "2.0", "method": "tools/call", "params": { "_meta": meta(), "name": "version" } }),
            json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": null } }),
            json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 77 } }),
            json!({ "jsonrpc": "2.0", "id": 9, "result": {} }),
            json!({ "jsonrpc": "2.0", "id": 6, "method": "ping" }),
        ],
        8,
    );
    let codes: Vec<(Option<&Value>, i64)> = ran.responses[..7]
        .iter()
        .map(|response| (response.get("id"), code(response)))
        .collect();
    assert_eq!(
        codes,
        [
            (None, -32600),
            (None, -32600),
            (Some(&json!(2)), -32600),
            (Some(&json!(3)), -32600),
            (None, -32600),
            (Some(&json!(4)), -32602),
            (Some(&json!(5)), -32601),
        ]
    );
    assert_eq!(ran.responses[7]["id"], 6);
    assert!(ran.calls.is_empty());
}

/// R1 to R3 of ADR 0150: the refusal is -32602, and nothing runs.
#[test]
fn a_refused_argument_runs_nothing() {
    let mut refused = vec![
        call(0, "check", json!({ "path": "/etc" })),
        call(0, "check", json!({ "path": "C:\\x" })),
        call(0, "check", json!({ "path": "\\\\host\\share" })),
        call(0, "check", json!({ "path": "../x" })),
        call(0, "fix", json!({ "path": "a/../../x", "write": true })),
        call(0, "fmt", json!({ "path": "a//b" })),
        call(0, "fmt", json!({ "path": "" })),
        call(0, "check", json!({ "path": "missing" })),
        call(0, "check", json!({ "depth": 1 })),
        call(0, "check", json!({ "tier": 2 })),
        call(0, "fmt", json!({ "write": "yes" })),
        call(0, "run", json!({})),
    ];
    if cfg!(unix) {
        refused.push(call(0, "fmt", json!({ "path": "out", "write": true })));
    }
    let ran = answered(&refused, refused.len());
    for (response, request) in ran.responses.iter().zip(&refused) {
        assert_eq!(code(response), -32602, "{request}");
    }
    assert!(ran.calls.is_empty());
}

#[test]
fn an_exit_code_gives_its_result() {
    let ran = answered(
        &[
            explain(1, "ERRORS"),
            explain(2, "USAGE"),
            explain(3, "CONFINED"),
            explain(4, "OK"),
        ],
        4,
    );
    let result = |at: usize| &ran.responses[at]["result"];
    assert_eq!(result(0)["isError"], true);
    assert_eq!(result(0)["structuredContent"]["schema"], "una.explain/1");
    assert_eq!(
        result(1)["structuredContent"],
        json!({ "schema": "una.mcp-refusal/1", "message": "error: no such code" })
    );
    assert_eq!(
        result(2)["structuredContent"],
        json!({
            "schema": "una.mcp-refusal/1",
            "message": "error: a link leads outside",
            "kind": "outside-root",
        })
    );
    assert_eq!(result(3)["isError"], false);
    for at in 0..4 {
        assert_eq!(result(at)["isError"], json!(at != 3));
        let text = result(at)["content"][0]["text"].as_str().unwrap();
        let text: Value = serde_json::from_str(text).unwrap();
        assert_eq!(text, result(at)["structuredContent"]);
    }
}

#[test]
fn an_internal_error_is_answered_and_ends_the_session() {
    for (code, document) in [
        ("INTERNAL", Some("u8001")),
        ("EMPTY", None),
        ("PANIC", None),
    ] {
        let ran = answered(&[explain(1, code)], 1);
        assert_eq!(ran.ended, Ended::Internal, "{code}");
        let result = &ran.responses[0]["result"];
        assert_eq!(result["isError"], true);
        let content = &result["structuredContent"];
        match document {
            Some(schema) => assert_eq!(content["schema"], schema),
            None => assert_eq!(content["diagnostics"][0]["code"], "U8001", "{code}"),
        }
    }
}

#[test]
fn a_running_call_leaves_the_server_answering_and_is_cancelled() {
    let ran = run_with(
        vec![
            line(&explain("run", "BLOCK")),
            Step::Wait,
            line(&json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" })),
            // An id in use is refused, and the call it names goes on.
            line(&explain("run", "OK")),
            line(&explain("wait", "OK")),
            line(
                &json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": "wait" } }),
            ),
            line(
                &json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": "run" } }),
            ),
            line(&explain("second", "BLOCK_WROTE")),
            Step::Wait,
        ],
        &settings(),
    );
    let ids: Vec<Value> = ran
        .responses
        .iter()
        .map(|response| response["id"].clone())
        .collect();
    // The two calls that the client cancelled, one running and one waiting, get no response.
    assert_eq!(json!(ids), json!([1, "run", "second"]));
    assert_eq!(code(&ran.responses[1]), -32600);
    // The end of the input cancelled the last one, which had written: an error, and never the
    // partial document.
    assert_eq!(code(&ran.responses[2]), -32800);
    assert!(!ran.lines[2].contains("partial"));
    let message = ran.responses[2]["error"]["message"].as_str().unwrap();
    assert!(message.contains("session ended"), "{message}");
    assert!(message.contains("written files"), "{message}");
    assert_eq!(ran.log, "");
    assert_eq!(ran.ended, Ended::Normally { dropped: 0 });
    assert_eq!(ran.calls.len(), 2);
}

#[test]
fn as_many_calls_wait_as_may_and_one_more_is_refused() {
    assert_eq!(MAX_WAITING, 16);
    let mut steps = vec![line(&explain("run", "BLOCK")), Step::Wait];
    for id in 0..=MAX_WAITING {
        steps.push(line(&explain(id, "OK")));
    }
    let ran = run_with(steps, &settings());
    // The last one is refused at once; the others wait until the session ends.
    assert_eq!(ran.responses[0]["id"], MAX_WAITING);
    assert_eq!(code(&ran.responses[0]), -32000);
    assert_eq!(ran.responses.len(), MAX_WAITING + 2);
    for (id, response) in ran.responses[1..=MAX_WAITING].iter().enumerate() {
        assert_eq!(response["id"], id);
        assert_eq!(code(response), -32800);
    }
    assert_eq!(ran.responses[MAX_WAITING + 1]["id"], "run");
    assert_eq!(ran.calls.len(), 1);
}

#[test]
fn waiting_calls_run_in_the_order_they_came() {
    let calls: Vec<Value> = (0..MAX_WAITING).map(|id| explain(id, "OK")).collect();
    let ran = answered(&calls, calls.len());
    let ids: Vec<Value> = ran.responses.iter().map(|r| r["id"].clone()).collect();
    assert_eq!(ids, (0..MAX_WAITING).map(Value::from).collect::<Vec<_>>());
    assert_eq!(ran.calls.len(), MAX_WAITING);
}

#[test]
fn a_call_past_its_time_limit_is_cancelled_and_the_next_one_runs() {
    let (release, hold) = mpsc::channel::<()>();
    let limited = Settings {
        call_limit: Duration::from_millis(1),
        ..settings()
    };
    // The input stays open until the test's own thread closes it, after the limit has passed.
    let closer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(1));
        drop(release);
    });
    let ran = run_with(
        vec![
            line(&explain(1, "BLOCK")),
            line(&explain(2, "OK")),
            Step::Wait,
            Step::Hold(hold),
        ],
        &limited,
    );
    closer.join().unwrap();
    assert_eq!(ran.responses.len(), 2);
    assert_eq!(ran.responses[0]["id"], 1);
    assert_eq!(code(&ran.responses[0]), -32800);
    let message = ran.responses[0]["error"]["message"].as_str().unwrap();
    assert!(message.contains("time limit"), "{message}");
    // The next one is served. Its own limit is as short, so it may pass it too.
    assert_eq!(ran.responses[1]["id"], 2);
    assert_eq!(ran.calls.len(), 2);
}

/// Rule 5.2: the client's cancellation comes after the time limit and before the call has ended.
/// No response is sent, and the log says that the call had written.
#[test]
fn a_cancellation_after_the_time_limit_still_leaves_no_response() {
    let limited = Settings {
        call_limit: Duration::from_millis(1),
        ..settings()
    };
    let (sender, started) = mpsc::channel();
    // The call ends once the response to `ping` is written, which comes after the cancellation.
    let (done, release) = mpsc::channel();
    let fake = Fake {
        started: Some(Mutex::new(sender)),
        release: Some(Mutex::new(release)),
        ..Fake::default()
    };
    let steps = vec![
        line(&explain(1, "LATE_WROTE")),
        Step::Wait,
        line(
            &json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 1 } }),
        ),
        line(&json!({ "jsonrpc": "2.0", "id": 2, "method": "ping" })),
    ];
    let input = Box::new(BufReader::new(Script::new(steps, started)));
    let mut output = Counted {
        bytes: Vec::new(),
        lines: 0,
        until: 1,
        done: Some(done),
    };
    let mut log = Vec::new();
    let ended = serve(input, &mut output, &mut log, &fake, &limited).unwrap();
    assert_eq!(ended, Ended::Normally { dropped: 0 });
    assert_eq!(
        String::from_utf8(output.bytes).unwrap(),
        "{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{}}\n"
    );
    assert_eq!(
        String::from_utf8(log).unwrap(),
        "una mcp: a call that the client cancelled had written files, which stay as written\n"
    );
}

#[test]
fn a_client_that_keeps_sending_does_not_hold_the_time_limit_off() {
    let limited = Settings {
        call_limit: Duration::from_millis(1),
        ..settings()
    };
    let ran = run_with(
        vec![
            line(&explain(1, "BLOCK")),
            Step::Wait,
            Step::Flood(Duration::from_millis(300)),
        ],
        &limited,
    );
    let ended = ran.responses.iter().find(|r| r["id"] == 1).unwrap();
    let message = ended["error"]["message"].as_str().unwrap();
    assert!(message.contains("time limit"), "{message}");
}

/// `{"write":false,"write":true}` is neither: the message is refused, and nothing runs.
#[test]
fn a_message_with_a_repeated_key_is_refused() {
    let request = |arguments: &str| {
        format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"_meta":{},"name":"fmt","arguments":{arguments}}}}}"#,
            meta()
        ) + "\n"
    };
    let ran = run_with(
        vec![
            Step::Line(request(r#"{"write":false,"write":true}"#)),
            Step::Line(request(r#"{"path":"pkg","path":"pkg"}"#)),
            // A notification gets no response, whatever it holds.
            Step::Line("{\"jsonrpc\":\"2.0\",\"method\":\"x\",\"method\":\"y\"}\n".to_owned()),
            Step::Line("[{\"a\":1,\"a\":2}]\n".to_owned()),
        ],
        &settings(),
    );
    let refused: Vec<(Option<&Value>, i64)> = ran
        .responses
        .iter()
        .map(|response| (response.get("id"), code(response)))
        .collect();
    let id = json!(1);
    assert_eq!(
        refused,
        [(Some(&id), -32600), (Some(&id), -32600), (None, -32600)]
    );
    assert!(ran.calls.is_empty());
    assert_eq!(ran.ended, Ended::Normally { dropped: 0 });
}

#[test]
fn a_message_past_a_bound_is_dropped_and_the_session_goes_on() {
    let request = |values: usize| {
        // The message, its four members and the one of `params` are six values.
        let elements = vec![json!(0); values - 6];
        json!({ "jsonrpc": "2.0", "id": 1, "method": "ping", "params": { "x": elements } })
    };
    let ran = answered(&[request(MAX_VALUES)], 1);
    assert_eq!(ran.ended, Ended::Normally { dropped: 0 });
    let ping = json!({ "jsonrpc": "2.0", "id": 2, "method": "ping" });
    let ran = answered(&[request(MAX_VALUES + 1), ping], 1);
    assert_eq!(ran.responses[0]["id"], 2);
    assert_eq!(ran.ended, Ended::Normally { dropped: 1 });
    assert!(ran.ended.reported());
    let diagnostic: Value = serde_json::from_str(ran.log.trim_end()).unwrap();
    assert_eq!(diagnostic["schema"], "una.diagnostic/1");
    assert_eq!(diagnostic["code"], "U7018");
    assert_eq!(
        diagnostic["limit"],
        json!({ "name": "MAX_VALUES", "bound": 2048, "seen": 2049 })
    );
    assert_eq!(
        diagnostic["message"],
        "una mcp dropped a message of the client: a message with more than 2048 values (MAX_VALUES)"
    );
}

#[test]
fn input_that_is_not_the_protocol_ends_the_session() {
    for (bytes, reason) in [
        ("Content-Length: 2\r\n\r\n{}", "not JSON"),
        ("{\"jsonrpc\"", "ended inside a message"),
        (&*"a".repeat(1024 * 1024 + 1), "MAX_MESSAGE"),
    ] {
        let mut text = settings();
        text.form = LogForm::Text;
        let ran = run_with(
            vec![
                line(&explain(1, "BLOCK")),
                Step::Wait,
                Step::Line(bytes.to_owned()),
            ],
            &text,
        );
        let Ended::Refused {
            dropped: 0,
            diagnostic,
        } = &ran.ended
        else {
            panic!("{:?}", ran.ended);
        };
        assert!(diagnostic.message.contains(reason), "{diagnostic:?}");
        assert!(ran.ended.reported());
        assert_eq!(ran.log, format!("error[U7018]: {}\n", diagnostic.message));
        // The running call is cancelled and answered.
        assert_eq!(ran.responses.len(), 1);
        assert_eq!(code(&ran.responses[0]), -32800);
    }
}

#[test]
fn an_output_that_fails_ends_the_session_and_its_call() {
    struct Closed;
    impl std::io::Write for Closed {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let (sender, started) = mpsc::channel();
    let fake = Fake {
        started: Some(Mutex::new(sender)),
        ..Fake::default()
    };
    let steps = vec![
        line(&explain(1, "BLOCK")),
        Step::Wait,
        line(&json!({ "jsonrpc": "2.0", "id": 2, "method": "ping" })),
    ];
    let input = Box::new(BufReader::new(Script::new(steps, started)));
    let error = serve(
        input,
        &mut Closed,
        &mut Vec::<u8>::new(),
        &fake,
        &settings(),
    )
    .unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe);
    assert_eq!(fake.running.load(Ordering::SeqCst), 0);
}
