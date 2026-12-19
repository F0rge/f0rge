//! Text produced by the legacy CPython business rules.

use std::fmt::{self, Write};

use serde::{
    Deserialize, Deserializer,
    de::{Error as _, MapAccess, Visitor},
};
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
    write_repr(&mut text, value, 0)?;
    Ok(text)
}

// Read the members as raw tokens. This preserves PostgreSQL's JSONB key order and
// keeps integers outside the machine range out of the serde_json f64 fallback.
struct Object<'a>(Vec<(String, &'a RawValue)>);

impl<'de> Deserialize<'de> for Object<'de> {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        struct Members;
        impl<'de> Visitor<'de> for Members {
            type Value = Object<'de>;

            fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
                out.write_str("a JSON object")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                let mut fields = Vec::new();
                while let Some(entry) = map.next_entry()? {
                    fields.push(entry);
                }
                Ok(Object(fields))
            }
        }
        decoder.deserialize_map(Members)
    }
}

fn write_repr(out: &mut String, value: &RawValue, depth: u16) -> Result<(), serde_json::Error> {
    if depth > 256 {
        return Err(serde_json::Error::custom(
            "archive JSON nesting limit exceeded",
        ));
    }
    let raw = value.get();
    match raw.as_bytes().first() {
        Some(b'n') => out.push_str("None"),
        Some(b't') => out.push_str("True"),
        Some(b'f') => out.push_str("False"),
        Some(b'"') => write_quoted(out, &serde_json::from_str::<String>(raw)?),
        Some(b'[') => {
            out.push('[');
            for (index, item) in serde_json::from_str::<Vec<&RawValue>>(raw)?
                .into_iter()
                .enumerate()
            {
                separate(out, index);
                write_repr(out, item, depth + 1)?;
            }
            out.push(']');
        }
        Some(b'{') => {
            out.push('{');
            for (index, (key, item)) in serde_json::from_str::<Object<'_>>(raw)?
                .0
                .into_iter()
                .enumerate()
            {
                separate(out, index);
                write_quoted(out, &key);
                out.push_str(": ");
                write_repr(out, item, depth + 1)?;
            }
            out.push('}');
        }
        _ if raw.contains(['.', 'e', 'E']) => {
            let float: f64 = raw.parse().map_err(serde_json::Error::custom)?;
            match Number::from_f64(float) {
                Some(number) => out.push_str(&number_text(&number)),
                None if float.is_sign_negative() => out.push_str("-inf"),
                None => out.push_str("inf"),
            }
        }
        _ => out.push_str(if raw == "-0" { "0" } else { raw }),
    }
    Ok(())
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
        let value = RawValue::from_string(value.to_string()).unwrap();
        assert_eq!(
            json_column_text(&value).unwrap(),
            r#"{"'": [None, "Café 'd'", '\xa0\n', True, 1e-05, '🪑']}"#
        );
        let top_level = RawValue::from_string(json!("Café\n").to_string()).unwrap();
        assert_eq!(json_column_text(&top_level).unwrap(), "Café\n");
    }
}
