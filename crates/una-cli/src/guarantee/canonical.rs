//! The canonical text of a JSON value (RFC 8785, the JSON Canonicalization Scheme) and the id of
//! a change over it (`spec/33 §8` rule 2, ADR 0128 rule 39).
//!
//! Every number of a snapshot is an integer below 2^53, which RFC 8785 writes as its decimal
//! digits, so no value here needs the scheme's rule for fractions.

use serde_json::Value;
use sha2::{Digest, Sha256};

/// The SHA-256 of `bytes`, in lowercase hex.
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// `value` as RFC 8785 writes it: no space, the keys of each object by their UTF-16 code units,
/// and strings with the shortest escapes. O(n log k) for n bytes and k keys per object.
pub(crate) fn canonical(value: &Value) -> String {
    let mut out = String::new();
    write(value, &mut out);
    out
}

fn write(value: &Value, out: &mut String) {
    match value {
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write(item, out);
            }
            out.push(']');
        }
        Value::Object(fields) => {
            let mut sorted: Vec<(&String, &Value)> = fields.iter().collect();
            sorted.sort_by(|(a, _), (b, _)| a.encode_utf16().cmp(b.encode_utf16()));
            out.push('{');
            for (index, (key, item)) in sorted.into_iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write(&Value::String(key.clone()), out);
                out.push(':');
                write(item, out);
            }
            out.push('}');
        }
        // serde_json writes a string with the escapes of RFC 8785: the two-character ones, and
        // `\u00xx` in lowercase for the other control characters.
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {
            out.push_str(&value.to_string());
        }
    }
}

/// The SHA-256 of the canonical text of `value`, in hex.
pub(crate) fn digest(value: &Value) -> String {
    sha256_hex(canonical(value).as_bytes())
}

/// The id of a change: `gd-` and the SHA-256 of the canonical text of the array
/// `["una.guarantee-change/1", category, subject at the baseline, subject at the head, digest
/// of the before value, digest of the after value]`, each `null` where that side has none.
pub(crate) fn change_id(
    category: &str,
    baseline: Option<&str>,
    current: Option<&str>,
    before: Option<&Value>,
    after: Option<&Value>,
) -> String {
    let text = |value: Option<String>| value.map_or(Value::Null, Value::String);
    let array = Value::Array(vec![
        Value::String("una.guarantee-change/1".to_owned()),
        Value::String(category.to_owned()),
        text(baseline.map(str::to_owned)),
        text(current.map(str::to_owned)),
        text(before.map(digest)),
        text(after.map(digest)),
    ]);
    format!("gd-{}", digest(&array))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{canonical, change_id, sha256_hex};

    #[test]
    fn keys_are_sorted_by_their_utf16_units_and_strings_take_the_shortest_escapes() {
        // U+1F600 is D83D DE00 in UTF-16, before U+FB33; by scalar value it is after.
        let value =
            json!({"\u{fb33}": 1, "\u{1f600}": 2, "b": [true, null], "a": "\u{8}\n\u{1f}\"é"});
        assert_eq!(
            canonical(&value),
            "{\"a\":\"\\b\\n\\u001f\\\"é\",\"b\":[true,null],\"\u{1f600}\":2,\"\u{fb33}\":1}"
        );
    }

    #[test]
    fn a_change_id_is_the_digest_of_the_fixed_array() {
        // ADR 0128 rule 39: the bytes are written out here, so a change of the scheme fails.
        let after = json!({"operation": "now", "capability": "Clock"});
        let after_digest = sha256_hex(br#"{"capability":"Clock","operation":"now"}"#);
        let array = format!(
            r#"["una.guarantee-change/1","authority.footprint.widened",null,"@footprint.Clock.now",null,"{after_digest}"]"#
        );
        assert_eq!(
            change_id(
                "authority.footprint.widened",
                None,
                Some("@footprint.Clock.now"),
                None,
                Some(&after)
            ),
            format!("gd-{}", sha256_hex(array.as_bytes()))
        );
    }

    #[test]
    fn a_change_id_is_pinned_and_depends_on_every_part() {
        let value = json!({"module": "m"});
        let id =
            |category, baseline, before| change_id(category, baseline, Some("m.f"), before, None);
        let ids = [
            id("trusted.module.added", None, None),
            id("trusted.module.changed", None, None),
            id("trusted.module.added", Some("m.f"), None),
            id("trusted.module.added", None, Some(&value)),
        ];
        assert_eq!(ids[0], PINNED);
        for (index, one) in ids.iter().enumerate() {
            assert_eq!(one.len(), 67);
            assert!(ids.iter().skip(index + 1).all(|other| other != one));
        }
    }

    /// Computed outside Rust: `printf '["una.guarantee-change/1","trusted.module.added",null,"m.f",null,null]' | shasum -a 256`.
    const PINNED: &str = "gd-2fc462ab0c68396de5504b70620e87d478e74b68d509da3effbd77c391bb9074";
}
