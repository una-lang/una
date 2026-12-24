//! The bounds of a JSON text that a peer sends, checked before the parser makes any value
//! (#2100): how deep its arrays and objects nest and how many values it holds. The servers of
//! `una`, `una lsp` (ADR 0063) and `una mcp` (ADR 0150 rule 3.3), share this one pass, each with
//! the number of values that its largest message allows ([`max_values`]).

use crate::Limit;

/// The deepest nesting of arrays and objects in a message. It is the bound of the parser itself:
/// `serde_json` refuses a text nested deeper than 127 containers (its recursion limit of 128
/// counts the value inside the innermost one). A transport checks the same bound first, so the
/// refusal names it.
pub const MAX_DEPTH: usize = 127;

/// The bytes of heap that one parsed value is counted as, an upper bound on 64-bit targets.
/// A `serde_json::Value` is 32 bytes, and the costliest shape is an object with one member,
/// as in `[{"":0},{"":0},...]`: its map allocates a whole B-tree leaf, with room for 11 keys
/// of 24 bytes and 11 values of 32 bytes, 632 bytes, for that one member. With the object's
/// own slot in the array around it, 32 bytes that the growth of the array holds up to three
/// times over while it moves (96 bytes), that is 728 bytes for 2 values, 364 a value. An
/// object whose members are such objects costs slightly more: 373 bytes a value was the
/// largest measured, and 512 leaves room for the rounding of the allocator.
pub const VALUE_COST: usize = 512;

/// The most values of a message of at most `bytes` bytes, so that at [`VALUE_COST`] bytes each
/// the values it parses to hold no more memory than the largest message.
pub const fn max_values(bytes: usize) -> usize {
    bytes / VALUE_COST
}

/// Why [`check_shape`] refused a text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PastBound {
    /// What was refused, naming the bound, for example `a message with more than 2048 values
    /// (MAX_VALUES)`.
    pub reason: String,
    /// The bound passed, `MAX_DEPTH` or `MAX_VALUES`, its value and the value seen: the first
    /// count past the bound, at which the pass stops.
    pub limit: Limit,
}

impl PastBound {
    fn new(name: &str, bound: usize, reason: String) -> PastBound {
        let bound = u64::try_from(bound).unwrap_or(u64::MAX);
        PastBound {
            reason,
            limit: Limit {
                name: name.to_owned(),
                bound,
                seen: bound.checked_add(1),
            },
        }
    }
}

/// Checks the JSON text `text` against `max_depth` and `max_values` in one pass over its bytes,
/// O(n) time and O(1) space, without making any value. Returns the number of values: 1 for the
/// text's own value, 1 for each element and 1 for each member, its key included.
///
/// The count is exact for a text that is JSON. For one that is not, it is an upper bound on
/// the values the parser makes before it stops: the parser makes an element or a member only
/// after the `[` or `{` that opens its container or after a `,`, and both readers agree on
/// where a string starts and ends up to the parser's first error.
pub fn check_shape(text: &[u8], max_depth: usize, max_values: usize) -> Result<usize, PastBound> {
    let mut depth: usize = 0;
    let mut values: usize = 1;
    // Whether the last token opened a container: its first element is not counted yet.
    let mut opened = false;
    let mut in_string = false;
    let mut escaped = false;
    for &byte in text {
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            continue;
        }
        match byte {
            b' ' | b'\t' | b'\n' | b'\r' => continue,
            b']' | b'}' => {
                opened = false;
                depth = depth.saturating_sub(1);
                continue;
            }
            _ => {}
        }
        if opened {
            opened = false;
            values += 1;
        }
        match byte {
            b'"' => in_string = true,
            b'[' | b'{' => {
                depth += 1;
                if depth > max_depth {
                    return Err(PastBound::new(
                        "MAX_DEPTH",
                        max_depth,
                        format!(
                            "a message nested deeper than {max_depth} arrays and objects (MAX_DEPTH)"
                        ),
                    ));
                }
                opened = true;
            }
            b',' => values += 1,
            _ => {}
        }
        // The count stops at the first value past the bound.
        if values > max_values {
            return Err(PastBound::new(
                "MAX_VALUES",
                max_values,
                format!("a message with more than {max_values} values (MAX_VALUES)"),
            ));
        }
    }
    Ok(values)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn past(name: &str, bound: u64) -> Limit {
        Limit {
            name: name.to_owned(),
            bound,
            seen: Some(bound + 1),
        }
    }

    #[test]
    fn values_at_the_bound_are_accepted_and_one_more_is_refused() {
        assert_eq!(check_shape(b"[0,1]", 1, 3), Ok(3));
        let over = check_shape(b"[0,1,2,3,4,5]", 1, 3).unwrap_err();
        assert_eq!(over.limit, past("MAX_VALUES", 3));
        assert_eq!(
            over.reason,
            "a message with more than 3 values (MAX_VALUES)"
        );
        assert_eq!(check_shape(br#"{"a":0,"b":1}"#, 1, 3), Ok(3));
        assert!(check_shape(br#"{"a":0,"b":1,"c":2}"#, 1, 3).is_err());
    }

    #[test]
    fn nesting_at_the_bound_is_accepted_and_one_level_more_is_refused() {
        assert_eq!(check_shape(b"[[]]", 2, 9), Ok(2));
        let over = check_shape(b"[[[[]]]]", 2, 9).unwrap_err();
        assert_eq!(over.limit, past("MAX_DEPTH", 2));
        assert_eq!(
            over.reason,
            "a message nested deeper than 2 arrays and objects (MAX_DEPTH)"
        );
        // The bound is the parser's own.
        let nested = |depth: usize| format!("{}{}", "[".repeat(depth), "]".repeat(depth));
        assert!(serde_json::from_str::<serde_json::Value>(&nested(MAX_DEPTH)).is_ok());
        assert!(serde_json::from_str::<serde_json::Value>(&nested(MAX_DEPTH + 1)).is_err());
        assert_eq!(
            check_shape(nested(MAX_DEPTH).as_bytes(), MAX_DEPTH, 1_000),
            Ok(MAX_DEPTH)
        );
        assert!(check_shape(nested(MAX_DEPTH + 1).as_bytes(), MAX_DEPTH, 1_000).is_err());
    }

    #[test]
    fn brackets_and_commas_inside_strings_are_text() {
        assert_eq!(check_shape(br#"["[,{","a\"b,[","\\",","]"#, 1, 5), Ok(5));
    }

    #[test]
    fn text_that_is_not_json_is_counted_too() {
        assert!(check_shape(b"[0,0,0,0", 1, 3).is_err());
        assert!(check_shape(b"[[[[", 3, 9).is_err());
    }

    #[test]
    fn the_values_of_a_message_hold_no_more_than_the_message() {
        assert!(std::mem::size_of::<serde_json::Value>() <= 32);
        assert_eq!(max_values(64 * 1024 * 1024), 131_072);
        assert_eq!(max_values(1024 * 1024), 2_048);
    }
}
