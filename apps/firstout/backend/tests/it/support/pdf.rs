//! Reading PDFs, as Python's tests do with pypdf.

use lopdf::Document;

/// The text of each page, one line per drawn string: pypdf's `page.extract_text()`.
#[track_caller]
pub fn pages(pdf: &[u8]) -> Vec<String> {
    let document = Document::load_mem(pdf).unwrap_or_else(|cause| panic!("not a PDF: {cause}"));
    let numbers = document.get_pages().into_keys();
    numbers
        .map(|number| document.extract_text(&[number]).unwrap())
        .collect()
}

/// Python's `_pdf_text`: the pages joined by a line break.
#[track_caller]
pub fn text(pdf: &[u8]) -> String {
    pages(pdf).join("\n")
}

/// Python's `tests/pdf_fixture.py::assert_pdf_openable`.
#[track_caller]
pub fn assert_openable(pdf: &[u8]) {
    let marker = b"startxref";
    assert!(
        pdf.starts_with(b"%PDF") && pdf.windows(marker.len()).any(|part| part == marker),
        "PDF missing %PDF header or startxref"
    );
}
