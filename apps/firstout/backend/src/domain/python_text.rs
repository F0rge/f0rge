//! Text produced by the legacy CPython business rules.

use std::fmt::Write;

use serde::de::Error as _;
use serde_json::{Number, value::RawValue};

use super::canonical_json::number_text;

#[path = "python_unicode_14.rs"]
mod unicode;

/// CPython 3.11's full, default Unicode case fold. In particular it expands ligatures and
/// sharp s, unifies Greek sigma, and handles dotted I without locale-specific rules.
pub fn casefold(text: &str) -> String {
    let mut folded = String::with_capacity(text.len());
    for ch in text.chars() {
        let code = u32::from(ch);
        if let Ok(index) = unicode::FOLD_EXCEPTIONS.binary_search_by_key(&code, |entry| entry.0) {
            folded.push_str(unicode::FOLD_EXCEPTIONS[index].1);
            continue;
        }
        let index = unicode::FOLD_RANGES.partition_point(|entry| entry.1 < code);
        let mapped = unicode::FOLD_RANGES
            .get(index)
            .and_then(|&(first, _, step, delta)| {
                let offset = code.checked_sub(first)?;
                offset
                    .is_multiple_of(step)
                    .then(|| code.wrapping_add_signed(delta))
            });
        folded.push(mapped.and_then(char::from_u32).unwrap_or(ch));
    }
    folded
}

/// Python's `str` of a value loaded from a legacy document column. Strings are returned
/// verbatim at the top level and quoted only inside lists and dictionaries.
pub(crate) fn json_column_text(value: &RawValue) -> Result<String, serde_json::Error> {
    if value.get().starts_with('"') {
        return serde_json::from_str(value.get());
    }
    let mut text = String::new();
    let mut raw = value.get();
    let mut depth = 0;
    while let Some(&next) = raw.as_bytes().first() {
        let consumed = match next {
            b'[' | b'{' => {
                depth += 1;
                if depth > 512 {
                    return Err(serde_json::Error::custom(
                        "archive JSON nesting limit exceeded",
                    ));
                }
                text.push(char::from(next));
                1
            }
            b']' | b'}' => {
                depth -= 1;
                text.push(char::from(next));
                1
            }
            b',' => {
                text.push_str(", ");
                1
            }
            b':' => {
                text.push_str(": ");
                1
            }
            b' ' | b'\r' | b'\n' | b'\t' => 1,
            b'"' => {
                let end = quoted_end(raw.as_bytes())
                    .ok_or_else(|| serde_json::Error::custom("unterminated archive JSON string"))?;
                let decoded = serde_json::from_str::<String>(&raw[..end])?;
                write_quoted(&mut text, &decoded);
                end
            }
            _ => {
                let end = raw
                    .bytes()
                    .position(|byte| {
                        matches!(byte, b',' | b']' | b'}' | b' ' | b'\r' | b'\n' | b'\t')
                    })
                    .unwrap_or(raw.len());
                write_atom(&mut text, &raw[..end])?;
                end
            }
        };
        raw = &raw[consumed..];
    }
    Ok(text)
}

/// Walk the already validated token stream once. This keeps JSONB member order and integer
/// tokens, and needs no recursive reads of nested lists or dictionaries.
fn quoted_end(bytes: &[u8]) -> Option<usize> {
    let mut index = 1;
    while let Some(byte) = bytes.get(index) {
        match byte {
            b'\\' => index += 2,
            b'"' => return Some(index + 1),
            _ => index += 1,
        }
    }
    None
}

fn write_atom(out: &mut String, raw: &str) -> Result<(), serde_json::Error> {
    match raw {
        "null" => out.push_str("None"),
        "true" => out.push_str("True"),
        "false" => out.push_str("False"),
        "-0" => out.push('0'),
        value if value.contains(['.', 'e', 'E']) => {
            let float: f64 = value.parse().map_err(serde_json::Error::custom)?;
            match Number::from_f64(float) {
                Some(number) => out.push_str(&number_text(&number)),
                None if float.is_sign_negative() => out.push_str("-inf"),
                None => out.push_str("inf"),
            }
        }
        value => out.push_str(value),
    }
    Ok(())
}

fn write_quoted(out: &mut String, text: &str) {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    out.push(quote);
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if ch == quote => {
                out.push('\\');
                out.push(ch);
            }
            ch if is_printable(ch) => out.push(ch),
            ch => {
                let code = u32::from(ch);
                let _ = match code {
                    0..=0xff => write!(out, "\\x{code:02x}"),
                    0x100..=0xffff => write!(out, "\\u{code:04x}"),
                    _ => write!(out, "\\U{code:08x}"),
                };
            }
        }
    }
    out.push(quote);
}

fn is_printable(ch: char) -> bool {
    let code = u32::from(ch);
    let index = unicode::PRINTABLE.partition_point(|&(_, end)| end < code);
    unicode::PRINTABLE
        .get(index)
        .is_some_and(|&(start, _)| start <= code)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn casefold_matches_unicode_14_python() {
        assert_eq!(
            casefold("Straße ﬃ ςΣ İı ꭰᎠ \u{1c89}"),
            "strasse ffi σσ i\u{307}ı ᎠᎠ \u{1c89}"
        );
    }

    #[test]
    fn json_column_text_matches_python_container_repr() {
        let value = json!({"'": [null, "Café 'd'", "\u{a0}\n", true, 1e-5, "🪑"]});
        let value = RawValue::from_string(value.to_string()).unwrap();
        assert_eq!(
            json_column_text(&value).unwrap(),
            r#"{"'": [None, "Café 'd'", '\xa0\n', True, 1e-05, '🪑']}"#
        );
        let top_level = RawValue::from_string(json!("Café\n").to_string()).unwrap();
        assert_eq!(json_column_text(&top_level).unwrap(), "Café\n");
    }
    #[test]
    fn archive_deep_legacy_json_keeps_python_repr_within_a_bounded_depth() {
        let nested = |depth: usize| {
            format!(
                "{}18446744073709551616{}",
                "[".repeat(depth),
                "]".repeat(depth)
            )
        };
        let raw = RawValue::from_string(nested(300)).unwrap();
        assert_eq!(json_column_text(&raw).unwrap(), nested(300));
        let raw = RawValue::from_string(nested(513)).unwrap();
        assert!(json_column_text(&raw).is_err());
    }
}
