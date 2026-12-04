//! The JSON form of a trace (`spec/11 §5`), shared by `una run --json`, `una test --json` and
//! the `--trace` file of a native executable (`spec/16 §3`), so that the interpreter and the
//! native backend write traces byte for byte alike.

use serde::Serialize;
use serde::ser::{SerializeMap, Serializer};

use crate::machine::{Event, EventOutcome};

/// Name and value pairs as a JSON object, in their order.
pub struct Pairs<'a>(pub &'a [(String, String)]);

impl Serialize for Pairs<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (name, value) in self.0 {
            map.serialize_entry(name, value)?;
        }
        map.end()
    }
}

/// An event of a trace, as `spec/11 §5` shows it.
#[derive(Serialize)]
pub struct EventDoc<'a> {
    seq: usize,
    /// The task's path, only inside a task of `together`, `first of` or `start` (`spec/19 §7`
    /// rule 1, `spec/27 §6`, `§7`).
    #[serde(skip_serializing_if = "str::is_empty")]
    task: &'a str,
    /// The operation; absent from a `cancelled` event, which names none (`spec/19 §7` rule 3).
    #[serde(skip_serializing_if = "Option::is_none")]
    instance: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    capability: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    op: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    args: Option<Pairs<'a>>,
    outcome: OutcomeDoc<'a>,
}

impl<'a> From<&'a Event> for EventDoc<'a> {
    fn from(event: &'a Event) -> Self {
        let operation = !matches!(
            event.outcome,
            EventOutcome::Cancelled
                | EventOutcome::Stop
                | EventOutcome::Timeout
                | EventOutcome::TaskAborted
                | EventOutcome::Unanswered(_)
        );
        EventDoc {
            seq: event.seq,
            task: &event.task,
            instance: operation.then_some(event.instance.as_str()),
            capability: operation.then_some(event.capability.as_str()),
            op: operation.then_some(event.op.as_str()),
            args: operation.then_some(Pairs(&event.args)),
            outcome: match &event.outcome {
                EventOutcome::Ok(value) => OutcomeDoc::Ok { value },
                EventOutcome::Fail { variant, value } => OutcomeDoc::Fail { variant, value },
                EventOutcome::Redacted(level) => OutcomeDoc::Redacted { level },
                // A started task that ended alone has the outcome of an abort, and names no
                // operation (ADR 0117 rule 10).
                EventOutcome::Aborted | EventOutcome::TaskAborted => OutcomeDoc::Aborted,
                EventOutcome::Cancelled => OutcomeDoc::Cancelled,
                EventOutcome::Stop => OutcomeDoc::Stop,
                EventOutcome::Timeout => OutcomeDoc::Timeout,
                EventOutcome::Interrupted => OutcomeDoc::Interrupted,
                EventOutcome::Unanswered(status) => OutcomeDoc::Unanswered { status: *status },
            },
        }
    }
}

/// How an operation, or the `do` line of an example, ended.
#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum OutcomeDoc<'a> {
    /// It returned this value.
    Ok {
        /// The value, in its Una form or redacted.
        value: &'a str,
    },
    /// It failed.
    Fail {
        /// The variant.
        variant: &'a str,
        /// The failure, in its Una form.
        value: &'a str,
    },
    /// It returned or failed, at an outcome label above `public` (S-45, #1552): only the
    /// label's level is shown.
    Redacted {
        /// The level, as `internal`.
        level: &'a str,
    },
    /// The run aborted before it ended.
    Aborted,
    /// The task was cancelled (`spec/19 §7` rule 3).
    Cancelled,
    /// A loop stopped at the start of an iteration (ADR 0116 rule 14).
    Stop,
    /// An iteration of a `for ever within`, or a `within`, passed its deadline (ADR 0116 rule
    /// 11, ADR 0117 rule 5).
    Timeout,
    /// An interruptible operation was waiting when its task was cancelled (ADR 0117 rules 4 and
    /// 10).
    Interrupted,
    /// A task ended holding a reply right, which the host answered (ADR 0123 rule 4.5).
    Unanswered {
        /// `500` or `503`.
        status: u16,
    },
}

/// One event as JSON, compact, as an element of [`trace_json`]: a trace written as it happens is
/// `[`, the events separated by `,`, and `]` (ADR 0117 rule 10).
///
/// Every hidden character above U+007E, and U+007F, of the program's values is written as a
/// `\u` escape, as in every `--json` document (`spec/13 §5`, #2638): the `--trace` file of
/// both engines decodes to the exact values and holds none of them raw. O(n) in the event.
pub fn event_json(event: &Event) -> String {
    serde_json::to_string(&EventDoc::from(event)).map_or_else(
        |_| "{}".to_owned(),
        |text| una_diag::text::json_escaped(&text).into_owned(),
    )
}

/// A trace as a JSON array of events, compact, as `una run --json` writes its `trace`, escaped
/// as [`event_json`] escapes an event.
pub fn trace_json(events: &[Event]) -> String {
    let docs: Vec<EventDoc<'_>> = events.iter().map(EventDoc::from).collect();
    serde_json::to_string(&docs).map_or_else(
        |_| "[]".to_owned(),
        |text| una_diag::text::json_escaped(&text).into_owned(),
    )
}
