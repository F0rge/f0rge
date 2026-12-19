//! Text produced by the legacy CPython business rules.

use std::fmt::Write;

use serde_json::Value;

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
pub(crate) fn json_column_text(value: Value) -> String {
    if let Value::String(text) = value {
        return text;
    }
    let mut text = String::new();
    write_repr(&mut text, &value);
    text
}

fn write_repr(out: &mut String, value: &Value) {
    match value {
        Value::Null => out.push_str("None"),
        Value::Bool(flag) => out.push_str(if *flag { "True" } else { "False" }),
        Value::Number(number) => out.push_str(&number_text(number)),
        Value::String(text) => write_quoted(out, text),
        Value::Array(values) => {
            out.push('[');
            for (index, item) in values.iter().enumerate() {
                separate(out, index);
                write_repr(out, item);
            }
            out.push(']');
        }
        Value::Object(fields) => {
            out.push('{');
            for (index, (key, item)) in fields.iter().enumerate() {
                separate(out, index);
                write_quoted(out, key);
                out.push_str(": ");
                write_repr(out, item);
            }
            out.push('}');
        }
    }
}

fn separate(out: &mut String, index: usize) {
    if index != 0 {
        out.push_str(", ");
    }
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
        assert_eq!(
            json_column_text(value),
            r#"{"'": [None, "Café 'd'", '\xa0\n', True, 1e-05, '🪑']}"#
        );
        assert_eq!(json_column_text(json!("Café\n")), "Café\n");
    }
}
