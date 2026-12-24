//! The messages of the protocol (ADR 0150 rules 1.2, 1.4 and 4.3): what a client's message asks,
//! and the text of each response. A response is one line of JSON, built as text so that a
//! command's document stands in it byte for byte.

use serde_json::{Map, Value, json};
use una_diag::text::quoted;

use crate::root::MAX_QUOTED;
use crate::tools::REFUSAL_SCHEMA;
use crate::{Outcome, Status};

/// The current revision of the Model Context Protocol that this release serves (rule 4.3).
pub const PROTOCOL: &str = "2026-07-28";

/// The last revision with the `initialize` handshake, served for hosts that still use it.
pub const LEGACY_PROTOCOL: &str = "2025-11-25";

/// The revisions that this release serves, the current one first.
const SUPPORTED: [&str; 2] = [PROTOCOL, LEGACY_PROTOCOL];

/// The members that the current revision requires of a result that a client may keep, each after a
/// comma: the server claims nothing, 0 ms, for this client alone.
const CACHE: &str = r#","ttlMs":0,"cacheScope":"private""#;

/// The key of a request's `_meta` that names the revision the request speaks.
const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";

/// The key of a request's `_meta` that holds the client's capabilities.
const CAPABILITIES_KEY: &str = "io.modelcontextprotocol/clientCapabilities";

/// The text that tells a host how to use the server: a fixed string of the release (rule 5.2).
const INSTRUCTIONS: &str = "Tools of the Una compiler, confined to one directory. Paths are relative to it. `fix` and `fmt` write files only with `write: true`. A result whose `isError` is true reports errors or a refusal; `explain` describes a diagnostic code.";

/// The id of a request: a string or an integer, never null.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Id(Value);

impl Id {
    /// The id `value`, `None` when it is neither a string nor an integer.
    pub(crate) fn new(value: &Value) -> Option<Id> {
        (value.is_string() || value.is_i64() || value.is_u64()).then(|| Id(value.clone()))
    }
}

/// A JSON-RPC error: its code, its message and its data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RpcError {
    code: i64,
    message: String,
    data: Option<Value>,
}

impl RpcError {
    fn new(code: i64, message: impl Into<String>) -> RpcError {
        RpcError {
            code,
            message: message.into(),
            data: None,
        }
    }

    /// The message is not a JSON-RPC 2.0 request.
    pub(crate) fn invalid_request(message: &str) -> RpcError {
        RpcError::new(-32600, message)
    }

    /// The server does not serve `method`.
    pub(crate) fn unknown_method(method: &str) -> RpcError {
        RpcError::new(
            -32601,
            format!("method not found: `{}`", quoted(method, MAX_QUOTED)),
        )
    }

    /// The parameters of a request are refused.
    pub(crate) fn invalid_params(message: impl Into<String>) -> RpcError {
        RpcError::new(-32602, message)
    }

    /// The server itself could not serve the request.
    pub(crate) fn internal(message: String) -> RpcError {
        RpcError::new(-32603, message)
    }

    /// As many calls wait as may wait (rule 5.2).
    pub(crate) fn busy(waiting: usize) -> RpcError {
        RpcError::new(
            -32000,
            format!("{waiting} calls wait already; send this one again when one has ended"),
        )
    }

    /// The call was cancelled by its time limit or by the end of the session. One that the client
    /// cancelled gets no response at all (rule 5.2).
    pub(crate) fn cancelled(message: String) -> RpcError {
        RpcError::new(-32800, message)
    }

    /// Whether the error refuses a revision.
    pub(crate) fn is_unsupported(&self) -> bool {
        self.code == -32022
    }

    /// The request names a revision that the server does not serve (rule 4.3).
    fn unsupported(requested: &str) -> RpcError {
        RpcError {
            code: -32022,
            message: "Unsupported protocol version".to_owned(),
            data: Some(json!({
                "supported": SUPPORTED,
                "requested": quoted(requested, MAX_QUOTED),
            })),
        }
    }
}

/// What one message of the client is.
#[derive(Debug)]
pub(crate) enum Incoming {
    /// A request, which gets one response.
    Request {
        /// Its id.
        id: Id,
        /// Its method.
        method: String,
        /// Its parameters, empty when it has none.
        params: Map<String, Value>,
    },
    /// `notifications/cancelled`, with the id it names.
    Cancel(Id),
    /// A message that asks for nothing: another notification, or a response, though the server
    /// sends no request.
    Nothing,
    /// A message that is not a JSON-RPC 2.0 request, with its id when that can be read.
    Invalid(Option<Id>, RpcError),
}

impl Incoming {
    /// What `message` is, of which an object has a key twice: an invalid request, or nothing when
    /// it is a notification, which gets no response.
    pub(crate) fn repeated(message: &Value) -> Incoming {
        let id = message.get("id");
        if id.is_none() && message.get("method").is_some_and(Value::is_string) {
            return Incoming::Nothing;
        }
        Incoming::Invalid(
            id.and_then(Id::new),
            RpcError::invalid_request("an object of the message has two members of one key"),
        )
    }

    /// Reads `message`.
    pub(crate) fn read(message: Value) -> Incoming {
        let Value::Object(mut message) = message else {
            return Incoming::Invalid(
                None,
                RpcError::invalid_request("a message is one JSON object, and there are no batches"),
            );
        };
        let has_id = message.contains_key("id");
        let id = message.get("id").and_then(Id::new);
        let method = match message.remove("method") {
            Some(Value::String(method)) => method,
            None if message.contains_key("result") || message.contains_key("error") => {
                return Incoming::Nothing;
            }
            _ => {
                return Incoming::Invalid(
                    id,
                    RpcError::invalid_request("a request has a `method`, which is a string"),
                );
            }
        };
        if message.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return Incoming::Invalid(
                id,
                RpcError::invalid_request("a request has the member `\"jsonrpc\": \"2.0\"`"),
            );
        }
        let params = match message.remove("params") {
            None => Some(Map::new()),
            Some(Value::Object(params)) => Some(params),
            Some(_) => None,
        };
        if !has_id {
            // A notification gets no response, whatever it holds.
            let cancelled = (method == "notifications/cancelled")
                .then_some(params)
                .flatten()
                .and_then(|params| params.get("requestId").and_then(Id::new));
            return cancelled.map_or(Incoming::Nothing, Incoming::Cancel);
        }
        let Some(id) = id else {
            return Incoming::Invalid(
                None,
                RpcError::invalid_request("the `id` of a request is a string or an integer"),
            );
        };
        match params {
            Some(params) => Incoming::Request { id, method, params },
            None => Incoming::Invalid(
                Some(id),
                RpcError::invalid_params("the `params` of a request are an object"),
            ),
        }
    }
}

/// The revision that a request speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Revision {
    /// [`PROTOCOL`], named by the request itself.
    Current,
    /// [`LEGACY_PROTOCOL`], agreed by `initialize` or named by the request.
    Legacy,
}

/// The revision that the `_meta` of `params` names, `None` when it names none. A revision that
/// the server does not serve is refused, and so is a request of the current revision without the
/// client's capabilities, which that revision requires.
pub(crate) fn named_revision(params: &Map<String, Value>) -> Result<Option<Revision>, RpcError> {
    let meta = match params.get("_meta") {
        None => return Ok(None),
        Some(Value::Object(meta)) => meta,
        Some(_) => return Err(RpcError::invalid_params("`_meta` is an object")),
    };
    match meta.get(VERSION_KEY) {
        None => Ok(None),
        Some(Value::String(version)) if version == PROTOCOL => {
            if meta.get(CAPABILITIES_KEY).is_some_and(Value::is_object) {
                Ok(Some(Revision::Current))
            } else {
                Err(RpcError::invalid_params(format!(
                    "a request of {PROTOCOL} has the object `{CAPABILITIES_KEY}` in its `_meta`"
                )))
            }
        }
        Some(Value::String(version)) if version == LEGACY_PROTOCOL => Ok(Some(Revision::Legacy)),
        Some(Value::String(version)) => Err(RpcError::unsupported(version)),
        Some(_) => Err(RpcError::invalid_params(format!(
            "`{VERSION_KEY}` is a string"
        ))),
    }
}

/// The error of a request that names no revision before any `initialize`.
pub(crate) fn no_revision() -> RpcError {
    RpcError::invalid_params(format!(
        "a request names its protocol revision in `_meta`, as `{VERSION_KEY}`, or follows `initialize`"
    ))
}

/// Checks the `protocolVersion` of `initialize`, a method of [`LEGACY_PROTOCOL`] only.
pub(crate) fn initialize_revision(params: &Map<String, Value>) -> Result<(), RpcError> {
    match params.get("protocolVersion") {
        Some(Value::String(version)) if version == LEGACY_PROTOCOL => Ok(()),
        // The current revision has no handshake.
        Some(Value::String(version)) if version == PROTOCOL => {
            Err(RpcError::unknown_method("initialize"))
        }
        Some(Value::String(version)) => Err(RpcError::unsupported(version)),
        _ => Err(RpcError::invalid_params(
            "`initialize` has a `protocolVersion`, which is a string",
        )),
    }
}

/// The server's name and version, `version` being the version of `una` (rule 4.4).
fn server_info(version: &str) -> Value {
    json!({ "name": "una", "version": version })
}

/// What the server can do, which no session changes: the tools of a fixed table.
fn capabilities() -> Value {
    json!({ "tools": { "listChanged": false } })
}

/// The result of `initialize`.
pub(crate) fn initialized(version: &str) -> Value {
    json!({
        "protocolVersion": LEGACY_PROTOCOL,
        "capabilities": capabilities(),
        "serverInfo": server_info(version),
        "instructions": INSTRUCTIONS,
    })
}

/// The members that the current revision adds to every result, each after a comma, or nothing in
/// the legacy one.
fn result_suffix(revision: Revision, version: &str) -> String {
    match revision {
        Revision::Current => format!(
            r#","resultType":"complete","_meta":{{"io.modelcontextprotocol/serverInfo":{}}}"#,
            server_info(version)
        ),
        Revision::Legacy => String::new(),
    }
}

/// The response to `id` whose result is the members `members`, a JSON text without its braces.
fn result_line(id: &Id, members: &str) -> String {
    format!(
        r#"{{"jsonrpc":"2.0","id":{},"result":{{{members}}}}}"#,
        id.0
    )
}

/// The response to `ping`.
pub(crate) fn pong(id: &Id, revision: Revision, version: &str) -> String {
    let suffix = result_suffix(revision, version);
    result_line(id, suffix.strip_prefix(',').unwrap_or_default())
}

/// The response to `initialize`.
pub(crate) fn initialize_response(id: &Id, version: &str) -> String {
    format!(
        r#"{{"jsonrpc":"2.0","id":{},"result":{}}}"#,
        id.0,
        initialized(version)
    )
}

/// The response to `server/discover`, a method of [`PROTOCOL`] only: the revisions served, the
/// capabilities and the instructions, with the server's name and version in `_meta`. It is the
/// same in every session of a release and holds no text of the project (rule 1.2).
pub(crate) fn discover_response(id: &Id, version: &str) -> String {
    let suffix = result_suffix(Revision::Current, version);
    result_line(
        id,
        &format!(
            r#""supportedVersions":{},"capabilities":{},"instructions":{}{CACHE}{suffix}"#,
            json!(SUPPORTED),
            capabilities(),
            Value::from(INSTRUCTIONS),
        ),
    )
}

/// The response to `tools/list`, with [`CACHE`] in the current revision.
pub(crate) fn tools_response(id: &Id, revision: Revision, version: &str) -> String {
    let cache = match revision {
        Revision::Current => CACHE,
        Revision::Legacy => "",
    };
    let suffix = result_suffix(revision, version);
    result_line(
        id,
        &format!(r#""tools":{}{cache}{suffix}"#, crate::tools::table()),
    )
}

/// The response that refuses the request `id`, or a message whose id could not be read.
pub(crate) fn error_response(id: Option<&Id>, error: &RpcError) -> String {
    let id = id.map_or_else(String::new, |id| format!(r#""id":{},"#, id.0));
    let mut body = json!({ "code": error.code, "message": error.message });
    if let (Value::Object(body), Some(data)) = (&mut body, &error.data) {
        body.insert("data".to_owned(), data.clone());
    }
    format!(r#"{{"jsonrpc":"2.0",{id}"error":{body}}}"#)
}

/// The document of an outcome: the command's own, byte for byte, or for a usage error the
/// refusal document. `None` when a command that ended with a document left none that is one line
/// and one object, which is a bug of the command.
pub(crate) fn document(outcome: &Outcome) -> Option<String> {
    if outcome.status == Status::Usage {
        // `schema` is written first, as in every document.
        let mut refusal = Map::new();
        refusal.insert(
            "message".to_owned(),
            String::from_utf8_lossy(&outcome.stderr).trim_end().into(),
        );
        if let Some(kind) = outcome.refusal {
            refusal.insert("kind".to_owned(), kind.into());
        }
        let members = una_diag::json_text(&refusal).ok()?;
        let members = members.strip_prefix('{')?;
        return Some(format!(r#"{{"schema":"{REFUSAL_SCHEMA}",{members}"#));
    }
    let text = std::str::from_utf8(&outcome.stdout).ok()?;
    let text = text.strip_suffix('\n').unwrap_or(text);
    (text.starts_with(r#"{"schema":"#) && text.ends_with('}') && !text.contains(['\n', '\r']))
        .then(|| text.to_owned())
}

/// The response to a tool call that ended with `document` (rule 1.4): the document as
/// `structuredContent`, the same text as one `text` item, and whether it is an error. O(length).
pub(crate) fn call_response(
    id: &Id,
    document: &str,
    is_error: bool,
    revision: Revision,
    version: &str,
) -> String {
    let suffix = result_suffix(revision, version);
    let text = Value::from(document);
    result_line(
        id,
        &format!(
            r#""content":[{{"type":"text","text":{text}}}],"structuredContent":{document},"isError":{is_error}{suffix}"#
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcome(status: Status, stdout: &str, stderr: &str) -> Outcome {
        Outcome {
            status,
            stdout: stdout.as_bytes().to_vec(),
            stderr: stderr.as_bytes().to_vec(),
            refusal: None,
            wrote: false,
        }
    }

    #[test]
    fn ids_are_strings_or_integers() {
        for id in [json!("a"), json!(0), json!(-1), json!(u64::MAX)] {
            assert!(Id::new(&id).is_some(), "{id}");
        }
        for id in [json!(null), json!(1.5), json!(true), json!([1]), json!({})] {
            assert!(Id::new(&id).is_none(), "{id}");
        }
    }

    #[test]
    fn a_refusal_document_has_its_schema_first_and_its_kind_only_when_given() {
        let mut refused = outcome(Status::Usage, "", "error: \"x\" is\nnot here\n");
        assert_eq!(
            document(&refused).unwrap(),
            r#"{"schema":"una.mcp-refusal/1","message":"error: \"x\" is\nnot here"}"#
        );
        refused.refusal = Some("outside-root");
        let parsed: Value = serde_json::from_str(&document(&refused).unwrap()).unwrap();
        assert_eq!(parsed["kind"], "outside-root");
        assert_eq!(parsed["schema"], REFUSAL_SCHEMA);
    }

    #[test]
    fn a_document_is_one_line_and_one_object() {
        let text = r#"{"schema":"una.version/1"}"#;
        let ended = outcome(Status::Success, &format!("{text}\n"), "");
        assert_eq!(document(&ended).as_deref(), Some(text));
        for broken in ["", "x", "{\"schema\":1}\n{\"schema\":2}\n", "[]\n", "{}\n"] {
            assert_eq!(document(&outcome(Status::Errors, broken, "")), None);
        }
    }

    #[test]
    fn the_document_stands_in_the_response_byte_for_byte() {
        let text = r#"{"schema":"x/1","text":"\u202e","n":1.0}"#;
        let id = Id::new(&json!("a\"b")).unwrap();
        for revision in [Revision::Current, Revision::Legacy] {
            let line = call_response(&id, text, false, revision, "0.0.0");
            assert!(line.contains(&format!(r#""structuredContent":{text},"#)));
            let parsed: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(parsed["id"], "a\"b");
            assert_eq!(parsed["result"]["content"][0]["text"], text);
            assert_eq!(
                parsed["result"].get("resultType").is_some(),
                revision == Revision::Current
            );
        }
    }
}
