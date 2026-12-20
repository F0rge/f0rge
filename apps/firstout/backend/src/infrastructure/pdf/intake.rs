//! Embedded page text for the document reader. Scans are handled by the model port.

use lopdf::Document;

use crate::domain::text::strip;

pub fn page_text(data: &[u8]) -> String {
    let Ok(document) = Document::load_mem(data) else {
        return String::new();
    };
    document
        .get_pages()
        .into_keys()
        .filter_map(|page| {
            let text = document.extract_text(&[page]).ok()?;
            let text = strip(&text);
            (!text.is_empty()).then(|| format!("--- page {page} ---\n{text}"))
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}
