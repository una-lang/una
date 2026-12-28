//! JSON-RPC 2.0 messages over a byte stream, one a line, as the stdio transport of the Model
//! Context Protocol sends them (ADR 0150 rule 1.1).
//!
//! The peer on the input is not trusted with memory (rule 3.4): a line holds at most
//! [`MAX_MESSAGE`] bytes, and one past the bound is refused once the bound is passed, before
//! more of it is buffered. The JSON text of a line has two more bounds, [`MAX_DEPTH`] and
//! [`MAX_VALUES`], checked by one pass over its bytes before the parser makes any value
//! ([`una_diag::json_bounds`], shared with `una lsp`). While it is parsed, a message then holds
//! at most five times [`MAX_MESSAGE`]: the line, the text of its strings (at most three times
//! the line while a string with escapes grows) and its values.

use std::io::{self, BufRead, Write};

use serde_json::Value;
pub use una_diag::json_bounds::MAX_DEPTH;
use una_diag::{Limit, json_bounds};

/// The largest message, in bytes, the line feed that ends it not counted. The input of every
/// tool is a few short strings, so 1 MiB is far above what a client needs.
pub const MAX_MESSAGE: usize = 1024 * 1024;

/// The most values in a message, its own value, each element and each member, so that they hold
/// no more memory than the largest message ([`json_bounds::max_values`]): 2,048.
pub const MAX_VALUES: usize = json_bounds::max_values(MAX_MESSAGE);

/// The most characters of the parser's own message that a refusal quotes.
const MAX_QUOTED: usize = 256;

/// Why the transport refused a message: what it says, and the bound passed when there is one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Refusal {
    /// What was refused, naming the bound when one was passed.
    pub(crate) reason: String,
    /// The bound passed, its value and the value seen; `None` when no bound was passed.
    pub(crate) limit: Option<Limit>,
}

impl Refusal {
    /// A refusal of the form of the input: no bound was passed.
    fn form(reason: String) -> Refusal {
        Refusal {
            reason,
            limit: None,
        }
    }
}

/// Why [`read_message`] returned no message.
#[derive(Debug)]
pub(crate) enum Refused {
    /// The message is past [`MAX_DEPTH`] or [`MAX_VALUES`]. Its line was read whole, so the
    /// next message starts where it should and the input can still be read.
    Message(Refusal),
    /// An object of the message has two members of one key. The parser keeps the last of them, so
    /// this is not what the client may have shown to its user: the message is refused whole.
    Repeated(Value),
    /// The line is past [`MAX_MESSAGE`], is not JSON or is cut short: the peer does not speak
    /// the protocol, and the input is read no further.
    Stream(Refusal),
    /// The input could not be read: an error of the input itself, not of what it holds.
    Input(io::Error),
}

/// Reads one message: `None` at the end of the input between two lines. O(n) time in the bytes
/// of the line, and at most [`MAX_MESSAGE`] of them are ever held.
pub(crate) fn read_message(input: &mut dyn BufRead) -> Result<Option<Value>, Refused> {
    let Some(line) = read_line(input)? else {
        return Ok(None);
    };
    let written = json_bounds::check_shape(&line, MAX_DEPTH, MAX_VALUES).map_err(|past| {
        Refused::Message(Refusal {
            reason: past.reason,
            limit: Some(past.limit),
        })
    })?;
    let message: Value = serde_json::from_slice(&line).map_err(|error| {
        // The parser's message quotes no byte of the line today; it is escaped all the same.
        let error = una_diag::text::quoted(&error.to_string(), MAX_QUOTED);
        Refused::Stream(Refusal::form(format!("a line that is not JSON: {error}")))
    })?;
    // The count of a JSON text is exact, and the parser drops a value only when a later member
    // has its key.
    if values(&message) == written {
        Ok(Some(message))
    } else {
        Err(Refused::Repeated(message))
    }
}

/// The values of `value`, as [`json_bounds::check_shape`] counts them in a text: its own, and
/// those of each element and each member. O(n), nested at most [`MAX_DEPTH`] deep.
fn values(value: &Value) -> usize {
    1 + match value {
        Value::Array(elements) => elements.iter().map(values).sum(),
        Value::Object(members) => members.values().map(values).sum(),
        _ => 0,
    }
}

/// Reads one line, without the line feed that ends it: `None` at the end of the input before
/// any byte. A line that the end of the input cuts is refused, whatever it holds.
fn read_line(input: &mut dyn BufRead) -> Result<Option<Vec<u8>>, Refused> {
    let mut line = Vec::new();
    loop {
        let available = match input.fill_buf() {
            Ok(available) => available,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(Refused::Input(error)),
        };
        if available.is_empty() {
            if line.is_empty() {
                return Ok(None);
            }
            return Err(Refused::Stream(Refusal::form(format!(
                "the input ended inside a message, after {} bytes and before its line feed",
                line.len()
            ))));
        }
        let room = MAX_MESSAGE - line.len();
        let newline = available
            .iter()
            .take(room + 1)
            .position(|&byte| byte == b'\n');
        if let Some(at) = newline {
            line.extend_from_slice(available.get(..at).unwrap_or_default());
            input.consume(at + 1);
            return Ok(Some(line));
        }
        if available.len() > room {
            let bound = u64::try_from(MAX_MESSAGE).unwrap_or(u64::MAX);
            return Err(Refused::Stream(Refusal {
                reason: format!("a message longer than {MAX_MESSAGE} bytes (MAX_MESSAGE)"),
                limit: Some(Limit {
                    name: "MAX_MESSAGE".to_owned(),
                    bound,
                    seen: bound.checked_add(1),
                }),
            }));
        }
        let read = available.len();
        line.extend_from_slice(available);
        input.consume(read);
    }
}

/// Writes `message`, a JSON text that holds no line feed, as one line.
pub(crate) fn write_line(output: &mut dyn Write, message: &str) -> io::Result<()> {
    output.write_all(message.as_bytes())?;
    output.write_all(b"\n")?;
    output.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufReader, Cursor};

    fn limit(name: &str, bound: u64) -> Option<Limit> {
        Some(Limit {
            name: name.to_owned(),
            bound,
            seen: Some(bound + 1),
        })
    }

    /// The refusal of the first message of `bytes`, and whether the input can still be read.
    fn refusal_of(bytes: &[u8]) -> (Refusal, bool) {
        match read_message(&mut Cursor::new(bytes)) {
            Err(Refused::Message(refusal)) => (refusal, true),
            Err(Refused::Stream(refusal)) => (refusal, false),
            Err(Refused::Input(error)) => panic!("an error of the input: {error}"),
            Err(Refused::Repeated(message)) => panic!("a repeated key: {message}"),
            Ok(message) => panic!("accepted: {message:?}"),
        }
    }

    #[test]
    fn messages_are_lines_and_the_end_between_two_is_the_end() {
        let mut input = Cursor::new(b"{\"a\":1}\n[2]\r\n".to_vec());
        assert_eq!(
            read_message(&mut input).unwrap(),
            Some(serde_json::json!({ "a": 1 }))
        );
        assert_eq!(
            read_message(&mut input).unwrap(),
            Some(serde_json::json!([2]))
        );
        assert_eq!(read_message(&mut input).unwrap(), None);
    }

    #[test]
    fn a_message_at_the_limit_is_accepted_and_one_byte_more_is_refused() {
        // A string of the largest size, its quotes included.
        let line = |length: usize| format!("\"{}\"\n", "a".repeat(length - 2));
        for capacity in [1, 4096, 2 * MAX_MESSAGE] {
            let mut input =
                BufReader::with_capacity(capacity, Cursor::new(line(MAX_MESSAGE).into_bytes()));
            let read = read_message(&mut input).unwrap().unwrap();
            assert_eq!(read.as_str().map(str::len), Some(MAX_MESSAGE - 2));
            let mut input =
                BufReader::with_capacity(capacity, Cursor::new(line(MAX_MESSAGE + 1).into_bytes()));
            match read_message(&mut input) {
                Err(Refused::Stream(refusal)) => {
                    assert_eq!(refusal.limit, limit("MAX_MESSAGE", 1_048_576));
                    assert_eq!(
                        refusal.reason,
                        "a message longer than 1048576 bytes (MAX_MESSAGE)"
                    );
                }
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn a_line_that_never_ends_is_refused_at_the_limit() {
        for capacity in [1, 1 << 16] {
            let mut endless = BufReader::with_capacity(capacity, io::repeat(b'a'));
            assert!(matches!(
                read_message(&mut endless),
                Err(Refused::Stream(_))
            ));
        }
    }

    #[test]
    fn values_and_depth_at_their_limits_are_accepted_and_one_more_drops_the_message() {
        assert_eq!(MAX_VALUES, 2_048);
        let array = |values: usize| format!("[{}0]\n", "0,".repeat(values - 2));
        let nested = |depth: usize| format!("{}{}\n", "[".repeat(depth), "]".repeat(depth));
        for at in [array(MAX_VALUES), nested(MAX_DEPTH)] {
            assert!(read_message(&mut Cursor::new(at)).unwrap().is_some());
        }
        for (over, bound) in [
            (array(MAX_VALUES + 1), limit("MAX_VALUES", 2_048)),
            (nested(MAX_DEPTH + 1), limit("MAX_DEPTH", 127)),
        ] {
            let mut input = Cursor::new(format!("{over}{{}}\n"));
            match read_message(&mut input) {
                Err(Refused::Message(refusal)) => assert_eq!(refusal.limit, bound),
                other => panic!("{other:?}"),
            }
            // The next message is read.
            assert_eq!(
                read_message(&mut input).unwrap(),
                Some(serde_json::json!({}))
            );
        }
    }

    #[test]
    fn a_repeated_key_refuses_the_message_and_the_next_one_is_read() {
        for text in [
            r#"{"a":1,"a":1}"#,
            r#"{"a":{"write":false,"write":true}}"#,
            // The same key, written in two ways.
            r#"[{"a":1,"\u0061":[2,3]}]"#,
        ] {
            let mut input = Cursor::new(format!("{text}\n{{}}\n"));
            assert!(
                matches!(read_message(&mut input), Err(Refused::Repeated(_))),
                "{text}"
            );
            assert_eq!(
                read_message(&mut input).unwrap(),
                Some(serde_json::json!({}))
            );
        }
        for text in [
            r#"{"a":{"a":1},"b":[{"a":1},{"a":1}]}"#,
            r#"{"a":[],"b":{},"c":[[],{}],"d":"\",\"a\":1"}"#,
            "[ ]",
            "null",
        ] {
            let read = read_message(&mut Cursor::new(format!("{text}\n")));
            assert!(matches!(read, Ok(Some(_))), "{text}");
        }
    }

    #[test]
    fn input_that_is_not_the_protocol_ends_the_reading() {
        for bytes in [
            &b"{not json}\n"[..],
            b"\n",
            b"{\"a\":\"\xff\"}\n",
            b"{} {}\n",
            // Cut short, even after a whole JSON text.
            b"{\"jsonrpc\"",
            b"{}",
        ] {
            let (refusal, readable) = refusal_of(bytes);
            assert_eq!(refusal.limit, None, "{}", refusal.reason);
            assert!(!readable, "{}", refusal.reason);
        }
    }
}
