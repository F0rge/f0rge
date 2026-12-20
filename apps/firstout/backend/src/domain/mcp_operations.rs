//! Durable MCP write receipts and argument identities shared by Python and Rust.

use std::{collections::BTreeMap, fmt::Write};

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::identity::hex;

pub struct Operation {
    pub id: Uuid,
    pub token_version: i32,
    pub request_id: Uuid,
    pub action_name: String,
    pub arguments: Value,
    pub result: Option<Value>,
    pub completed_at: Option<DateTime<Utc>>,
}

impl Operation {
    pub fn receipt(&self) -> Value {
        let mut receipt = json!({
            "operation_id": self.id,
            "request_id": self.request_id,
            "action": self.action_name,
        });
        if self.completed_at.is_some() {
            receipt["status"] = json!("completed");
            receipt["result"] = json!(self.result);
            return receipt;
        }
        let state = self
            .result
            .as_ref()
            .and_then(|result| result["state"].as_str());
        let (status, message) = match state {
            Some("failed") => (
                "failed",
                format!(
                    "{} To try again, call run_write with a new request ID.",
                    self.result
                        .as_ref()
                        .and_then(|result| result["message"].as_str())
                        .unwrap_or("None")
                ),
            ),
            Some("started") => (
                "unknown",
                concat!(
                    "This request was started and its outcome was not recorded. It may still be ",
                    "running, so look it up again. If it stays unknown, check the record in ",
                    "Firstout before retrying with a new request ID."
                )
                .into(),
            ),
            _ => (
                "not_executed",
                concat!(
                    "This earlier request did not move stock. Do not retry it. ",
                    "If the user asks for a new change, call run_write with a new request ID."
                )
                .into(),
            ),
        };
        receipt["status"] = json!(status);
        receipt["message"] = json!(message);
        receipt
    }
}

/// Retain only the digest and the path fields from a generated route action's inputs.
pub fn route_arguments(values: &Value, path_fields: &[String]) -> Value {
    let mut canonical = String::new();
    encode_canonical(values, &mut canonical);
    let path: BTreeMap<_, _> = path_fields
        .iter()
        .map(|name| (name, &values[name]))
        .collect();
    json!({"sha256": hex(&Sha256::digest(canonical.as_bytes())), "path": path})
}

fn encode_canonical(value: &Value, out: &mut String) {
    match value {
        Value::Object(fields) => {
            out.push('{');
            for (index, (key, value)) in fields
                .iter()
                .collect::<BTreeMap<_, _>>()
                .into_iter()
                .enumerate()
            {
                if index != 0 {
                    out.push(',');
                }
                ascii_json(&json!(key).to_string(), out);
                out.push(':');
                encode_canonical(value, out);
            }
            out.push('}');
        }
        Value::Array(values) => {
            out.push('[');
            for (index, value) in values.iter().enumerate() {
                if index != 0 {
                    out.push(',');
                }
                encode_canonical(value, out);
            }
            out.push(']');
        }
        Value::String(_) => ascii_json(&value.to_string(), out),
        Value::Number(number) if number.is_f64() => {
            let text = number.to_string();
            if let Some((mantissa, exponent)) = text.split_once('e')
                && let Ok(exponent) = exponent.parse::<i32>()
            {
                let _ = write!(out, "{mantissa}e{exponent:+03}");
            } else {
                out.push_str(&text);
            }
        }
        _ => out.push_str(&value.to_string()),
    }
}

fn ascii_json(encoded: &str, out: &mut String) {
    for ch in encoded.chars() {
        if ch < '\u{7f}' {
            out.push(ch);
        } else {
            for unit in ch.encode_utf16(&mut [0; 2]) {
                let _ = write!(out, "\\u{unit:04x}");
            }
        }
    }
}
