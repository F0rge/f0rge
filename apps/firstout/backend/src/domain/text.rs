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
