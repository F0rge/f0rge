//! OpenRouter chat completions, Python's `_post_chat` in `services/document_intake/extract.py`.

use std::time::Duration;

use serde_json::{Value, json};

use super::http::HTTP;
use crate::{
    application::ports::{DocumentModel, ModelAnswer},
    config::Config,
    domain::{
        error::{Error, Result},
        text::strip,
    },
};

pub struct OpenRouter {
    url: String,
    api_key: String,
}

impl OpenRouter {
    pub fn new(config: &Config) -> Self {
        let base = match config.openrouter_base_url.trim_end_matches('/') {
            "" => "https://openrouter.ai/api/v1",
            base => base,
        };
        let path = "/chat/completions";
        Self {
            url: format!("{}{path}", base.trim_end_matches(path)),
            api_key: strip(&config.openrouter_api_key).to_owned(),
        }
    }
}

impl DocumentModel for OpenRouter {
    fn complete(&self, request: &Value, timeout: Duration) -> Result<ModelAnswer> {
        if self.api_key.is_empty() {
            return Err(Error::unavailable(
                json!({"code": "document_llm_unconfigured"}),
            ));
        }
        let response = HTTP
            .post(&self.url)
            .bearer_auth(&self.api_key)
            .timeout(timeout)
            .json(request)
            .send()
            .map_err(|_| {
                Error::validation("The document reader could not be reached. Try again.")
            })?;
        let status = response.status();
        if status.as_u16() >= 400 {
            tracing::warn!(status = status.as_u16(), "document intake model refused");
            return Ok(ModelAnswer::Refused(status.as_u16()));
        }
        response
            .json()
            .map(ModelAnswer::Body)
            .map_err(|_| Error::internal("Document model returned an invalid response body"))
    }
}
