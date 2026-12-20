//! Reading CSV files people upload, as Python's `csv.reader(io.StringIO(text))` does.

use super::{
    error::{Error, Result},
    text::{strip, words},
};

/// Python's `csv.field_size_limit`, in characters.
const FIELD_LIMIT: usize = 131_072;

#[derive(Clone, Copy, PartialEq)]
enum State {
    StartRecord,
    StartField,
    InField,
    InQuotes,
    QuoteInQuotes,
    /// After a line's `\r`: only its `\n` may follow.
    AfterReturn,
}

/// The text of an uploaded file without its byte order mark. `None` unless it is UTF-8.
pub fn decode(content: &[u8]) -> Option<&str> {
    let text = std::str::from_utf8(content).ok()?;
    Some(text.strip_prefix('\u{feff}').unwrap_or(text))
}

/// The rows of a comma separated file. A blank line is an empty row.
///
/// A `\r` alone does not end a line: Python's reader raises there, which nobody catches, so
/// it is an internal error here too. The same goes for an enormous field.
pub fn rows(text: &str) -> Result<Vec<Vec<String>>> {
    let broken = |reason: &str| Error::internal(format!("Unreadable CSV: {reason}"));
    let (mut rows, mut row) = (Vec::new(), Vec::new());
    let (mut field, mut length) = (String::new(), 0);
    let mut state = State::StartRecord;
    for line in text.split_inclusive('\n') {
        for ch in line.chars() {
            state = match (state, ch) {
                (State::AfterReturn, '\n' | '\r') => State::AfterReturn,
                (State::AfterReturn, _) => {
                    return Err(broken("new-line character in unquoted field"));
                }
                (State::InQuotes, '"') => State::QuoteInQuotes,
                (State::StartRecord | State::StartField, '"') => State::InQuotes,
                (State::StartRecord, '\n' | '\r') => State::AfterReturn,
                (State::StartField | State::InField | State::QuoteInQuotes, '\n' | '\r') => {
                    row.push(std::mem::take(&mut field));
                    State::AfterReturn
                }
                (
                    State::StartRecord | State::StartField | State::InField | State::QuoteInQuotes,
                    ',',
                ) => {
                    row.push(std::mem::take(&mut field));
                    State::StartField
                }
                (state, ch) => {
                    length = if field.is_empty() { 1 } else { length + 1 };
                    if length > FIELD_LIMIT {
                        return Err(broken("field larger than field limit"));
                    }
                    field.push(ch);
                    match state {
                        State::InQuotes | State::QuoteInQuotes if ch == '"' => State::InQuotes,
                        State::InQuotes => State::InQuotes,
                        _ => State::InField,
                    }
                }
            };
        }
        // The end of a line ends the record, except inside quotes.
        if state == State::InQuotes {
            continue;
        }
        if matches!(
            state,
            State::StartField | State::InField | State::QuoteInQuotes
        ) {
            row.push(std::mem::take(&mut field));
        }
        rows.push(std::mem::take(&mut row));
        state = State::StartRecord;
    }
    // A quote that never closed.
    if state == State::InQuotes {
        row.push(field);
        rows.push(row);
    }
    Ok(rows)
}

/// Whether a row has nothing but blanks.
pub fn is_blank(row: &[String]) -> bool {
    row.iter().all(|cell| strip(cell).is_empty())
}

/// The first alias some header has, whatever the capitals and blanks.
pub fn find_column(headers: &[String], aliases: &[&str]) -> Option<usize> {
    let normalized: Vec<String> = headers
        .iter()
        .map(|header| {
            let words: Vec<&str> = words(header).collect();
            words.join(" ").to_lowercase()
        })
        .collect();
    aliases
        .iter()
        .find_map(|alias| normalized.iter().position(|header| header == alias))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every expected value was printed by Python's `csv.reader`.
    #[test]
    fn rows_match_pythons_reader() {
        let cases: [(&str, &[&[&str]]); 12] = [
            ("", &[]),
            ("a,b\r\nc,d\n", &[&["a", "b"], &["c", "d"]]),
            ("a\n\nb", &[&["a"], &[], &["b"]]),
            ("a,\n,", &[&["a", ""], &["", ""]]),
            ("\"a,\"\"b\"\"\",c\n", &[&["a,\"b\"", "c"]]),
            ("\"two\nlines\",x\n", &[&["two\nlines", "x"]]),
            ("\"a\"b\",c\n", &[&["ab\"", "c"]]),
            ("a\"b\",c\n", &[&["a\"b\"", "c"]]),
            ("\"open,\nend", &[&["open,\nend"]]),
            ("x\n\"", &[&["x"], &[""]]),
            ("\"\"\n", &[&[""]]),
            ("a\r\r\nb", &[&["a"], &["b"]]),
        ];
        for (text, expected) in cases {
            assert_eq!(rows(text).unwrap(), expected, "{text:?}");
        }
        assert!(rows("a,b\rc,d").is_err());
        assert!(rows(&"x".repeat(FIELD_LIMIT)).is_ok());
        assert!(rows(&"x".repeat(FIELD_LIMIT + 1)).is_err());
    }

    #[test]
    fn columns_are_found_by_the_first_alias() {
        let headers = ["Value Date", " Transaction   DATE "].map(str::to_owned);
        assert_eq!(
            find_column(&headers, &["date", "transaction date", "value date"]),
            Some(1)
        );
        assert_eq!(find_column(&headers, &["debit"]), None);
        assert_eq!(decode(b"\xef\xbb\xbfDate"), Some("Date"));
        assert_eq!(decode(b"\xff"), None);
    }
}
