//! A session: the loop that reads the client's messages, runs one call at a time and answers
//! (ADR 0150 rules 1.2, 3.4 and 5.2).

use std::collections::VecDeque;
use std::io::{self, BufRead, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::Scope;
use std::time::Instant;

use serde_json::{Map, Value};
use una_diag::{Code, Diagnostic, Location, Position};

use crate::protocol::{self, Id, Incoming, Revision, RpcError};
use crate::tools::Call;
use crate::transport::{Refusal, Refused, read_message, write_line};
use crate::{Commands, Ended, LogForm, Outcome, Settings, Status};

/// The most calls that wait while one runs. More are refused with the JSON-RPC error -32000.
pub const MAX_WAITING: usize = 16;

/// Why a call that the end of the session stops has no result.
const SESSION_ENDED: &str = "the session ended before the call";

/// What the loop is told, by the thread that reads the input and by the one that runs a call.
enum Event {
    /// A message of the client.
    Message(Value),
    /// A message of the client with a repeated key.
    Repeated(Value),
    /// A message that was refused and dropped; the input goes on.
    Dropped(Refusal),
    /// A line that was refused, after which the input is read no further.
    Refused(Refusal),
    /// The input failed to be read.
    Failed(io::Error),
    /// The input ended between two messages.
    End,
    /// The running call ended.
    Finished(Outcome),
}

/// A call that waits.
struct Waiting {
    id: Id,
    call: Call,
    revision: Revision,
}

/// The call that runs.
struct Running {
    id: Id,
    revision: Revision,
    /// Set to cancel it.
    cancel: Arc<AtomicBool>,
    /// When its time limit passes; `None` once it is cancelled.
    deadline: Option<Instant>,
    /// What cancelled it, `None` while nothing did.
    cancelled: Option<Cancelled>,
}

/// What cancelled a call.
enum Cancelled {
    /// The client, which gets no message about the call any more (rule 5.2).
    Client,
    /// The server, for this reason, which the call's error gives.
    Server(String),
}

impl Running {
    /// Cancels the call for `reason`, on the server's side; what cancelled it first stays.
    fn cancel(&mut self, reason: impl Into<String>) {
        self.stop();
        self.cancelled
            .get_or_insert_with(|| Cancelled::Server(reason.into()));
    }

    /// Cancels the call for the client. This holds over a time limit that passed before, since
    /// the call's error was not written yet.
    fn cancel_for_client(&mut self) {
        self.stop();
        self.cancelled = Some(Cancelled::Client);
    }

    fn stop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.deadline = None;
    }
}

/// Serves MCP on `input` and `output` until the end of the input, and runs the tools through
/// `commands`. `ping` and `tools/list` are answered while a call runs, calls in the order they
/// came. Every request gets one response, on one line of `output`, which nothing else writes,
/// but a call that the client cancelled before its response gets none.
///
/// A message past a bound is never silent: each refusal is a U7018 diagnostic, which names the
/// bound, written as one line of the log's form to `log`. A message past [`MAX_DEPTH`] or
/// [`MAX_VALUES`] is dropped, and the session goes on. A line past [`MAX_MESSAGE`], one that is
/// not JSON and one cut short by the end of the input end the session.
///
/// When the session ends, for any reason, the running call is cancelled and `serve` waits for
/// it, so that no solver child and no write of a file outlives the session.
///
/// [`MAX_DEPTH`]: crate::MAX_DEPTH
/// [`MAX_VALUES`]: crate::MAX_VALUES
/// [`MAX_MESSAGE`]: crate::MAX_MESSAGE
pub fn serve(
    input: Box<dyn BufRead + Send>,
    output: &mut dyn Write,
    log: &mut dyn Write,
    commands: &dyn Commands,
    settings: &Settings,
) -> io::Result<Ended> {
    // One message at most waits between the threads, so a client that sends faster than the
    // server reads fills its own pipe and not the server's memory.
    let (sender, receiver) = mpsc::sync_channel(1);
    let reader = sender.clone();
    // Not joined: a read of stdin cannot be interrupted, and the thread ends with the process.
    std::thread::Builder::new().spawn(move || {
        let mut input = input;
        loop {
            let (event, last) = match read_message(&mut *input) {
                Ok(Some(message)) => (Event::Message(message), false),
                Ok(None) => (Event::End, true),
                Err(Refused::Repeated(message)) => (Event::Repeated(message), false),
                Err(Refused::Message(refusal)) => (Event::Dropped(refusal), false),
                Err(Refused::Stream(refusal)) => (Event::Refused(refusal), true),
                Err(Refused::Input(error)) => (Event::Failed(error), true),
            };
            if reader.send(event).is_err() || last {
                return;
            }
        }
    })?;
    std::thread::scope(|scope| {
        let mut session = Session {
            scope,
            commands,
            settings,
            sender,
            output,
            log,
            running: None,
            waiting: VecDeque::new(),
            legacy: false,
            dropped: 0,
        };
        let ended = session.run(&receiver);
        // On an error of the output too, no call outlives the session. Without the receiver, the
        // call's own report cannot block, so the scope can join its thread.
        if let Some(running) = &mut session.running {
            running.cancel(SESSION_ENDED);
        }
        drop(receiver);
        ended
    })
}

/// The state of a session.
struct Session<'scope, 'env, 'io> {
    scope: &'scope Scope<'scope, 'env>,
    commands: &'env dyn Commands,
    settings: &'env Settings,
    sender: mpsc::SyncSender<Event>,
    output: &'io mut dyn Write,
    log: &'io mut dyn Write,
    running: Option<Running>,
    /// At most [`MAX_WAITING`] calls, in the order they came.
    waiting: VecDeque<Waiting>,
    /// Whether `initialize` agreed on the legacy revision.
    legacy: bool,
    dropped: usize,
}

impl Session<'_, '_, '_> {
    /// Handles events until the session ends.
    fn run(&mut self, receiver: &mpsc::Receiver<Event>) -> io::Result<Ended> {
        loop {
            match self.next(receiver) {
                Event::Message(message) => self.message(Incoming::read(message))?,
                Event::Repeated(message) => self.message(Incoming::repeated(&message))?,
                Event::Dropped(refusal) => {
                    self.dropped += 1;
                    self.report(&refusal_diagnostic(refusal, true));
                }
                Event::Finished(outcome) => {
                    if self.finished(&outcome)? {
                        self.refuse_waiting()?;
                        return Ok(Ended::Internal);
                    }
                    self.start_next()?;
                }
                Event::End => {
                    if self.close(receiver)? {
                        return Ok(Ended::Internal);
                    }
                    return Ok(Ended::Normally {
                        dropped: self.dropped,
                    });
                }
                Event::Refused(refusal) => {
                    let diagnostic = refusal_diagnostic(refusal, false);
                    self.report(&diagnostic);
                    if self.close(receiver)? {
                        return Ok(Ended::Internal);
                    }
                    return Ok(Ended::Refused {
                        dropped: self.dropped,
                        diagnostic: Box::new(diagnostic),
                    });
                }
                Event::Failed(error) => {
                    self.log_line(&format!(
                        "una mcp: stopped reading the client's messages: {error}"
                    ));
                    if self.close(receiver)? {
                        return Ok(Ended::Internal);
                    }
                    return Err(error);
                }
            }
        }
    }

    /// The next event. Once the running call's time limit has passed, the call is cancelled before
    /// anything more is received, so a client that keeps sending cannot hold the limit off, and
    /// the wait goes on for what comes next, the call's end included.
    fn next(&mut self, receiver: &mpsc::Receiver<Event>) -> Event {
        // The session holds a sender, so the channel never disconnects; were it to, the session
        // would end.
        if let Some(running) = &mut self.running
            && let Some(deadline) = running.deadline
        {
            let left = deadline.saturating_duration_since(Instant::now());
            if !left.is_zero() {
                match receiver.recv_timeout(left) {
                    Ok(event) => return event,
                    Err(RecvTimeoutError::Disconnected) => return Event::End,
                    Err(RecvTimeoutError::Timeout) => {}
                }
            }
            running.cancel(format!(
                "the call passed its time limit of {} s",
                self.settings.call_limit.as_secs()
            ));
        }
        receiver.recv().unwrap_or(Event::End)
    }

    /// Ends the session's calls: those that wait get an error, and the one that runs is
    /// cancelled and waited for. Returns whether it ended with an internal compiler error.
    fn close(&mut self, receiver: &mpsc::Receiver<Event>) -> io::Result<bool> {
        self.refuse_waiting()?;
        let Some(running) = &mut self.running else {
            return Ok(false);
        };
        running.cancel(SESSION_ENDED);
        // The input's thread has sent its last event, so only the call's end comes.
        while let Ok(event) = receiver.recv() {
            if let Event::Finished(outcome) = event {
                return self.finished(&outcome);
            }
        }
        Ok(false)
    }

    /// Answers every waiting call: the session ends before its turn.
    fn refuse_waiting(&mut self) -> io::Result<()> {
        for call in std::mem::take(&mut self.waiting) {
            self.refuse(
                Some(&call.id),
                &RpcError::cancelled(SESSION_ENDED.to_owned()),
            )?;
        }
        Ok(())
    }

    /// Handles one message of the client.
    fn message(&mut self, message: Incoming) -> io::Result<()> {
        match message {
            Incoming::Nothing => Ok(()),
            Incoming::Invalid(id, error) => self.refuse(id.as_ref(), &error),
            Incoming::Cancel(id) => {
                self.cancel(&id);
                Ok(())
            }
            Incoming::Request { id, method, params } => {
                let known = self.running.as_ref().is_some_and(|call| call.id == id)
                    || self.waiting.iter().any(|call| call.id == id);
                if known {
                    let error =
                        RpcError::invalid_request("a call with this `id` has not ended yet");
                    return self.refuse(Some(&id), &error);
                }
                match self.request(&id, &method, &params) {
                    Ok(Answer::Now(response)) => write_line(self.output, &response),
                    Ok(Answer::Call(call, revision)) => self.admit(Waiting { id, call, revision }),
                    Err(error) => self.refuse(Some(&id), &error),
                }
            }
        }
    }

    /// What a request asks. A revision that the server does not serve is refused first, then a
    /// method that it does not have, then a request without a revision.
    fn request(
        &mut self,
        id: &Id,
        method: &str,
        params: &Map<String, Value>,
    ) -> Result<Answer, RpcError> {
        let named = protocol::named_revision(params);
        let version = &self.settings.version;
        match method {
            "initialize" => {
                named?;
                protocol::initialize_revision(params)?;
                self.legacy = true;
                Ok(Answer::Now(protocol::initialize_response(id, version)))
            }
            "server/discover" => match self.revision(named?)? {
                Revision::Current => Ok(Answer::Now(protocol::discover_response(id, version))),
                // The legacy revision does not have it.
                Revision::Legacy => Err(RpcError::unknown_method(method)),
            },
            "ping" => {
                // The legacy revision allows `ping` before `initialize`.
                let revision = named?.unwrap_or(Revision::Legacy);
                Ok(Answer::Now(protocol::pong(id, revision, version)))
            }
            "tools/list" => {
                let revision = self.revision(named?)?;
                if params.contains_key("cursor") {
                    return Err(RpcError::invalid_params(
                        "the tool table is one page, so no `cursor` exists",
                    ));
                }
                Ok(Answer::Now(protocol::tools_response(id, revision, version)))
            }
            "tools/call" => {
                let revision = self.revision(named?)?;
                let Some(Value::String(name)) = params.get("name") else {
                    return Err(RpcError::invalid_params(
                        "a call has the `name` of its tool, which is a string",
                    ));
                };
                let call =
                    Call::parse(name, params.get("arguments")).map_err(RpcError::invalid_params)?;
                Ok(Answer::Call(call, revision))
            }
            _ => {
                // A refused revision is told before the unknown method; a missing key is not.
                Err(match named {
                    Err(error) if error.is_unsupported() => error,
                    _ => RpcError::unknown_method(method),
                })
            }
        }
    }

    /// The revision of a request that names `named`: by default the one `initialize` agreed on.
    fn revision(&self, named: Option<Revision>) -> Result<Revision, RpcError> {
        named
            .or(self.legacy.then_some(Revision::Legacy))
            .ok_or_else(protocol::no_revision)
    }

    /// Starts `call` when none runs, or has it wait, or refuses it when too many wait.
    fn admit(&mut self, call: Waiting) -> io::Result<()> {
        if self.running.is_some() && self.waiting.len() >= MAX_WAITING {
            return self.refuse(Some(&call.id), &RpcError::busy(MAX_WAITING));
        }
        self.waiting.push_back(call);
        self.start_next()
    }

    /// Starts the first waiting call when none runs. A call whose path leads nowhere or outside
    /// the root is refused at its turn, with nothing run, and the next one starts.
    fn start_next(&mut self) -> io::Result<()> {
        while self.running.is_none()
            && let Some(Waiting { id, call, revision }) = self.waiting.pop_front()
        {
            let admitted = call
                .path()
                .map_or(Ok(()), |path| self.settings.root.admits(path));
            if let Err(rule) = admitted {
                self.refuse(Some(&id), &RpcError::invalid_params(rule))?;
                continue;
            }
            let cancel = Arc::new(AtomicBool::new(false));
            // The system can refuse a large stack, as a limit on virtual memory does: the command
            // then runs on the default one, as `una` itself does (#2357).
            let stack = self.commands.stack_bytes();
            let spawned = self
                .spawn(call.clone(), Arc::clone(&cancel), stack)
                .or_else(|_| self.spawn(call, Arc::clone(&cancel), None));
            match spawned {
                Ok(()) => {
                    self.running = Some(Running {
                        id,
                        revision,
                        cancel,
                        deadline: Instant::now().checked_add(self.settings.call_limit),
                        cancelled: None,
                    });
                }
                Err(error) => {
                    let error = RpcError::internal(format!(
                        "the system refused a thread for the call: {error}"
                    ));
                    self.refuse(Some(&id), &error)?;
                }
            }
        }
        Ok(())
    }

    /// Runs `call` on its own thread, with `stack` bytes of stack when given, which sends its outcome to the loop.
    fn spawn(&self, call: Call, cancel: Arc<AtomicBool>, stack: Option<usize>) -> io::Result<()> {
        let mut builder = std::thread::Builder::new();
        if let Some(bytes) = stack {
            builder = builder.stack_size(bytes);
        }
        let commands = self.commands;
        let sender = self.sender.clone();
        builder
            .spawn_scoped(self.scope, move || {
                // The CLI turns a panic of a command into U8001 itself. One that escapes it still
                // ends the call, as an internal error without a document.
                let run = std::panic::AssertUnwindSafe(|| commands.run(&call, &cancel));
                let outcome = std::panic::catch_unwind(run).unwrap_or(Outcome {
                    status: Status::Internal,
                    stdout: Vec::new(),
                    stderr: Vec::new(),
                    refusal: None,
                    wrote: false,
                });
                // Without a receiver the session has ended, and nobody waits for the outcome.
                let _ = sender.send(Event::Finished(outcome));
            })
            .map(|_| ())
    }

    /// Answers the running call, which ended with `outcome`. Returns whether it is an internal
    /// compiler error, after which the session ends.
    fn finished(&mut self, outcome: &Outcome) -> io::Result<bool> {
        let Some(running) = self.running.take() else {
            return Ok(outcome.status == Status::Internal);
        };
        // What a command says beside its document goes to the log; a usage error's message is in
        // the refusal document.
        if outcome.status != Status::Usage && !outcome.stderr.is_empty() {
            let _ = self
                .log
                .write_all(&outcome.stderr)
                .and_then(|()| self.log.flush());
        }
        let document = protocol::document(outcome);
        let internal = outcome.status == Status::Internal || document.is_none();
        match running.cancelled {
            None => {}
            Some(Cancelled::Client) => {
                if outcome.wrote {
                    self.log_line(
                        "una mcp: a call that the client cancelled had written files, which stay as written",
                    );
                }
                return Ok(internal);
            }
            Some(Cancelled::Server(reason)) => {
                let reason = if outcome.wrote {
                    format!("{reason}; it had written files, which stay as written")
                } else {
                    reason
                };
                self.refuse(Some(&running.id), &RpcError::cancelled(reason))?;
                return Ok(internal);
            }
        }
        let document = document.unwrap_or_else(no_document);
        let response = protocol::call_response(
            &running.id,
            &document,
            internal || outcome.status != Status::Success,
            running.revision,
            &self.settings.version,
        );
        write_line(self.output, &response)?;
        Ok(internal)
    }

    /// Cancels the call `id` for the client: one that waits never runs, one that runs stops, and
    /// neither gets a response. Another id is ignored, since the call may have ended while the
    /// notification came.
    fn cancel(&mut self, id: &Id) {
        if let Some(running) = &mut self.running
            && running.id == *id
        {
            running.cancel_for_client();
        } else {
            self.waiting.retain(|call| call.id != *id);
        }
    }

    /// Writes the error response to `id`.
    fn refuse(&mut self, id: Option<&Id>, error: &RpcError) -> io::Result<()> {
        write_line(self.output, &protocol::error_response(id, error))
    }

    /// Writes `diagnostic` to the log as one line of its form.
    fn report(&mut self, diagnostic: &Diagnostic) {
        let text = format!("error[{}]: {}", diagnostic.code, diagnostic.message);
        let line = match self.settings.form {
            LogForm::Text => text,
            // INVARIANT: a diagnostic always serializes: its keys are strings and its numbers
            // integers.
            LogForm::Json => una_diag::json_text(diagnostic).unwrap_or(text),
        };
        self.log_line(&line);
    }

    /// Writes one line to the log. A line that the log does not take is lost, and changes
    /// nothing else.
    fn log_line(&mut self, line: &str) {
        let _ = writeln!(self.log, "{line}").and_then(|()| self.log.flush());
    }
}

/// What a request is answered with.
enum Answer {
    /// This response.
    Now(String),
    /// The result of this call.
    Call(Call, Revision),
}

/// The empty file at 1:1: the client's bytes are no file of a package (`spec/13 §1`).
fn no_file() -> Location {
    let start = Position { line: 1, col: 1 };
    Location {
        file: String::new(),
        start,
        end: start,
    }
}

/// The U7018 diagnostic of a refused message.
fn refusal_diagnostic(refusal: Refusal, dropped: bool) -> Diagnostic {
    let what = if dropped {
        "una mcp dropped a message of the client"
    } else {
        "una mcp stopped reading the client's messages"
    };
    let message = format!("{what}: {}", refusal.reason);
    let mut diagnostic = Diagnostic::error(Code::U7018, message, no_file());
    diagnostic.limit = refusal.limit;
    diagnostic
}

/// The U8001 document of a command that ended without one.
fn no_document() -> String {
    let diagnostic = Diagnostic::error(
        Code::U8001,
        "internal error: the command ended without its document",
        no_file(),
    );
    // INVARIANT: a list of one diagnostic always serializes.
    una_diag::render_json(&[diagnostic]).unwrap_or_default()
}
