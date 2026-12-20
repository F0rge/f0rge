//! Blanks as Python's `str` sees them. Use these wherever the Python calls `.strip()` or
//! `.split()` without arguments, or matches `\s`.
//!
//! Rust's `trim` keeps U+001C to U+001F, which Python removes. Pydantic's string constraints
//! trim as Rust does. See `api::input::strip`.

/// `str.isspace()` of one character.
pub fn is_space(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, '\u{1c}'..='\u{1f}')
}

/// `str.strip()`.
pub fn strip(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// `str.split()`.
pub fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(is_space).filter(|word| !word.is_empty())
}

/// Parse integer text for stored rules and request fields. Only an overlong
/// plain input has a distinct size error. Invalid or overlong cleaned text
/// produces the ordinary parse error, as in the original request reader.
pub(crate) fn integer_text(text: &str) -> Option<Option<i128>> {
    if let Some(value) = plain_integer(text) {
        return Some(value);
    }
    let cleaned = tidy_integer(text)?;
    plain_integer(&cleaned)?.map(Some)
}

/// An optional minus and digits without a leading zero. `Some(None)`: longer than the 4,300
/// characters that the library reads.
fn plain_integer(text: &str) -> Option<Option<i128>> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let count = digits
        .bytes()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if count == 0 || (count > 1 && digits.starts_with('0')) {
        return None;
    }
    if text.len() - digits.len() + count > 4300 {
        return Some(None);
    }
    let limit = if text.starts_with('-') {
        i128::MIN
    } else {
        i128::MAX
    };
    (count == digits.len()).then(|| Some(text.parse().unwrap_or(limit)))
}

/// Takes off what `int("...")` forgives: blanks around it, a plus, leading zeros, `.0` and
/// single underscores between digits. `clean_int_str` in pydantic-core.
fn tidy_integer(text: &str) -> Option<String> {
    let text = text.trim();
    let text = match text.strip_prefix('+') {
        Some(rest) if rest.starts_with('-') => return None,
        Some(rest) => rest,
        None => text,
    };
    let (sign, text) = match text.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", text),
    };
    if !text.starts_with(|first: char| first.is_ascii_digit()) {
        return None;
    }
    // "0_0" ends in a digit and is zero; "0_" ends in an underscore and is refused below.
    let significant = text.trim_start_matches(['0', '_']);
    let text = match significant.chars().next() {
        None => text.get(text.len() - 1..)?,
        Some('.') => text.get(text.len() - significant.len() - 1..)?,
        Some(_) => significant,
    };
    let text = match text.split_once('.') {
        Some((whole, zeros)) if !zeros.is_empty() && zeros.bytes().all(|byte| byte == b'0') => {
            whole
        }
        _ => text,
    };
    let misplaced = text.starts_with('_') || text.ends_with('_') || text.contains("__");
    (!misplaced).then(|| format!("{sign}{}", text.replace('_', "")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitespace_matches_python() {
        // Every character for which Python 3.11 says `isspace()`.
        let blanks: String = (0x9..=0xd)
            .chain(0x1c..=0x20)
            .chain([0x85, 0xa0, 0x1680])
            .chain(0x2000..=0x200a)
            .chain([0x2028, 0x2029, 0x202f, 0x205f, 0x3000])
            .filter_map(char::from_u32)
            .collect();
        let all: String = ('\0'..=char::MAX).filter(|ch| is_space(*ch)).collect();
        assert_eq!(all, blanks);
        assert_eq!(strip(&format!("{blanks}a\u{1c}b{blanks}")), "a\u{1c}b");
        assert_eq!(strip(&blanks), "");
        assert_eq!(words("\u{1c}a\u{1f} b\n").collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(words(&blanks).count(), 0);
    }
}
