//! A one-line PDF for demo data that needs some document.

use super::{A4, Canvas};

pub fn build(title: &str) -> Vec<u8> {
    let mut page = Canvas::new(A4);
    page.draw_string(72.0, 800.0, title);
    page.save()
}

/// Whether the bytes look like a complete PDF.
pub fn is_openable(data: &[u8]) -> bool {
    data.starts_with(b"%PDF") && data.windows(9).any(|part| part == b"startxref")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_placeholder_is_openable() {
        assert!(is_openable(&build("Playground placeholder")));
        assert!(!is_openable(b"%PDF-1.4 cut short"));
        assert!(!is_openable(b"startxref"));
    }
}
