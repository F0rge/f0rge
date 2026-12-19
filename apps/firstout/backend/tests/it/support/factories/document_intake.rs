//! Supplier documents read by the model, and the answers it gives.

use actix_web::http::Method;
use firstout_backend::application::ports::ModelAnswer;
use serde_json::{Value, json};

use crate::support::{Client, Response, TestApp};

/// Python's `tests/fixtures/document_intake/sample_proforma.pdf`: a page with a text layer.
pub const PROFORMA_PDF: &[u8] = include_bytes!("../../fixtures/sample_proforma.pdf");

/// What the model reads from it, Python's `proforma.json`.
pub fn read_proforma() -> Value {
    serde_json::from_str(include_str!("../../fixtures/proforma.json")).unwrap()
}

/// The model's next answer is this JSON, with the usage Python's `_usage` reports.
pub fn model_answers(app: &TestApp, content: &Value) {
    let answer = json!({
        "model": "test/mock",
        "choices": [{"message": {"content": content.to_string()}}],
        "usage": {"prompt_tokens": 12, "completion_tokens": 30, "total_tokens": 42},
    });
    let documents = &app.fakes().documents;
    documents.answer_with(Ok(ModelAnswer::Body(answer)));
}

/// Uploads a document to be read. Queue the model's answer first.
pub async fn extract(client: &Client, name: &str, content_type: &str, file: &[u8]) -> Response {
    let path = "/api/v1/document-intake/proformas/extract";
    let request = client.request(Method::POST, path);
    let files = [("file", name, content_type, file)];
    request.multipart(&[], &files).send().await
}

/// Uploads the sample while the model reads `document` from it. Returns the review.
pub async fn review(app: &TestApp, client: &Client, document: &Value) -> Value {
    model_answers(app, document);
    let name = "sample_proforma.pdf";
    let answer = extract(client, name, "application/pdf", PROFORMA_PDF).await;
    answer.expect(200)
}

/// Saves a reviewed proforma. The caller checks the answer.
pub async fn confirm_proforma(client: &Client, payload: &Value) -> Response {
    let path = "/api/v1/document-intake/proformas/confirm";
    let request = client.request(Method::POST, path);
    let payload = payload.to_string();
    let file = (
        "file",
        "sample_proforma.pdf",
        "application/pdf",
        PROFORMA_PDF,
    );
    let request = request.multipart(&[("payload", &payload)], &[file]);
    request.send().await
}

/// Whether any flag on a review or a line has this code.
pub fn flagged(record: &Value, code: &str) -> bool {
    let flags = record["flags"].as_array().unwrap();
    flags.iter().any(|flag| flag["code"] == code)
}
