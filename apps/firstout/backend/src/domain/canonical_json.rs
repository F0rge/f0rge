//! Fingerprints of records, byte for byte as the Python made them: stored hashes and signed
//! selections from before the port must still match.

use std::fmt::Write;

use serde_json::{Number, Value};
use sha2::{Digest, Sha256};

use super::identity::hex;

/// SHA-256 of `serialized_payload`, in hexadecimal.
pub fn payload_hash(payload: &Value) -> String {
    hex(&Sha256::digest(serialized_payload(payload)))
}

/// Python's `json.dumps(payload, sort_keys=True, separators=(",", ":"), default=str)`.
///
/// JSON has no decimals, dates or UUIDs. Put them in the payload as the text Python's `str`
/// gives: `2.50`, `2026-01-31`, and `2026-01-31 10:00:00` with a blank for a date and time.
pub fn serialized_payload(payload: &Value) -> String {
    let mut text = String::new();
    write_value(&mut text, payload);
    text
}

/// Puts lists of records in the order of their `id` or `sku_id`: the order rows loaded in is
/// not an edit. The scale of a decimal is not one either, so write decimals with
/// `quantity_text` first.
pub fn canonical(value: Value) -> Value {
    match value {
        Value::Object(fields) => fields
            .into_iter()
            .map(|(key, item)| (key, canonical(item)))
            .collect(),
        Value::Array(items) => {
            let mut items: Vec<Value> = items.into_iter().map(canonical).collect();
            let has_id = |item: &Value| item.get("id").or_else(|| item.get("sku_id")).is_some();
            if items.iter().all(has_id) {
                items.sort_by_cached_key(record_key);
            }
            Value::Array(items)
        }
        other => other,
    }
}

/// Python's `str(item.get("id", item.get("sku_id")))`.
fn record_key(item: &Value) -> String {
    match item.get("id").or_else(|| item.get("sku_id")) {
        Some(Value::String(text)) => text.clone(),
        None | Some(Value::Null) => "None".into(),
        Some(other) => serialized_payload(other),
    }
}

fn write_value(out: &mut String, value: &Value) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(flag) => out.push_str(if *flag { "true" } else { "false" }),
        Value::Number(number) => out.push_str(&number_text(number)),
        Value::String(text) => write_string(out, text),
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_value(out, item);
            }
            out.push(']');
        }
        Value::Object(fields) => {
            let mut fields: Vec<_> = fields.iter().collect();
            fields.sort_by_key(|(key, _)| *key);
            out.push('{');
            for (index, (key, item)) in fields.into_iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_string(out, key);
                out.push(':');
                write_value(out, item);
            }
            out.push('}');
        }
    }
}

/// Everything but printable ASCII becomes `\uXXXX`, in surrogate pairs above U+FFFF.
fn write_string(out: &mut String, text: &str) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            ' '..='~' => out.push(ch),
            _ => {
                for unit in ch.encode_utf16(&mut [0; 2]) {
                    // Writing to a String cannot fail.
                    let _ = write!(out, "\\u{unit:04x}");
                }
            }
        }
    }
    out.push('"');
}

/// Python's `repr` of a float: plain digits from 1e-4 up to 1e16, else an exponent of at least
/// two digits.
pub(super) fn number_text(number: &Number) -> String {
    let float = match number.as_f64() {
        Some(float) if number.is_f64() => float,
        _ => return number.to_string(),
    };
    let scientific = format!("{float:e}");
    let (digits, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let exponent: i32 = exponent.parse().unwrap_or_default();
    if float == 0.0 || (-4..16).contains(&exponent) {
        let plain = float.to_string();
        return if plain.contains('.') {
            plain
        } else {
            format!("{plain}.0")
        };
    }
    let sign = if exponent < 0 { '-' } else { '+' };
    format!("{digits}e{sign}{:02}", exponent.abs())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Text and hash come from Python's `payload_hash` of the same payload.
    #[test]
    fn matches_python_byte_for_byte() {
        let payload = json!({
            "b": [1, 2.5, 1e16, 1e-5, 1.0, -0.0, 123456789012345680.0, 5e-324],
            "a": {"é": "\u{2014} \u{1f600} \" \\ \n\u{7f}\u{1}/", "z": null, "B": true},
            "n": 12345678901234567890_u64,
        });
        assert_eq!(
            serialized_payload(&payload),
            r#"{"a":{"B":true,"z":null,"\u00e9":"\u2014 \ud83d\ude00 \" \\ \n\u007f\u0001/"},"b":[1,2.5,1e+16,1e-05,1.0,-0.0,1.2345678901234568e+17,5e-324],"n":12345678901234567890}"#
        );
        assert_eq!(
            payload_hash(&payload),
            "ac9ab5a06f7dad9b48fc75df25ec307721ec85593f739ab6cff6221ae5aaed75"
        );
    }

    #[test]
    fn only_lists_of_records_are_sorted() {
        let sorted = canonical(json!({
            "lines": [{"id": "b", "n": [3, 1]}, {"id": "a"}],
            "skus": [{"sku_id": "2"}, {"sku_id": "1"}],
            "mixed": [{"id": "b"}, {"name": "a"}],
        }));
        assert_eq!(
            sorted,
            json!({
                "lines": [{"id": "a"}, {"id": "b", "n": [3, 1]}],
                "skus": [{"sku_id": "1"}, {"sku_id": "2"}],
                "mixed": [{"id": "b"}, {"name": "a"}],
            })
        );
    }
}
