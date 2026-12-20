//! Safe route addressing, outcome translation and receipt projections.

use serde_json::{Map, Value, json};

pub const UNAVAILABLE: &str = "This action is unavailable with your current access";
const READ_FAILED: &str = "Firstout could not complete this action. Try again later.";
const UNKNOWN_OUTCOME: &str = concat!(
    "Firstout could not confirm the outcome of this request. Look it up with ",
    "operations_lookup. If it stays unknown, check the record in Firstout before ",
    "retrying with a new request ID."
);
const MAX_RESULT_BYTES: usize = 128 * 1024;

#[derive(Clone)]
pub struct Route {
    pub method: String,
    pub path: String,
    pub path_fields: Vec<String>,
    pub query_fields: Vec<(String, String)>,
}

impl Route {
    pub fn reads(&self) -> bool {
        self.method == "GET"
    }

    pub fn path_with(&self, arguments: &Value) -> Result<String, String> {
        let mut path = self.path.clone();
        for field in &self.path_fields {
            let value = &arguments[field];
            let encoded = value.to_string();
            let segment = value.as_str().unwrap_or(&encoded);
            if value.is_null()
                || segment.bytes().next().is_none_or(|ch| ch == b'.')
                || !segment
                    .bytes()
                    .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'.' | b'_' | b'~' | b'-'))
            {
                return Err(field.clone());
            }
            path = path.replace(&format!("{{{field}}}"), segment);
        }
        Ok(path)
    }

    pub fn no_answer(&self) -> RouteOutcome {
        RouteOutcome {
            audit: "failed",
            status: None,
            result: None,
            error: Some(
                if self.reads() {
                    READ_FAILED
                } else {
                    UNKNOWN_OUTCOME
                }
                .to_owned(),
            ),
            receipt: None,
        }
    }

    pub fn interpret(&self, status: u16, content: &[u8]) -> RouteOutcome {
        if status >= 500 {
            return self.no_answer();
        }
        let payload = serde_json::from_slice::<Value>(content).unwrap_or(Value::Null);
        let mut outcome = RouteOutcome {
            audit: "success",
            status: Some(status),
            result: None,
            error: None,
            receipt: None,
        };
        if matches!(status, 401 | 403) {
            outcome.audit = "denied";
            outcome.error = Some(UNAVAILABLE.to_owned());
            return outcome;
        }
        if status >= 300 {
            outcome.audit = "failed";
            outcome.error = Some(refusal(status, &payload));
            return outcome;
        }
        if !self.reads() {
            outcome.receipt = Some(receipt_fields(status, &payload));
        }
        if content.len() > MAX_RESULT_BYTES {
            if self.reads() {
                outcome.audit = "failed";
                outcome.error = Some(format!(
                    "This result is {} KB and the limit is 128 KB. Narrow it with the action's filters or limit, or use the matching *_find action.",
                    content.len() / 1024,
                ));
            }
        } else {
            outcome.result = Some(match payload {
                Value::Null => json!({}),
                Value::Object(_) => payload,
                Value::Array(_) => json!({"items": payload}),
                _ => json!({"value": payload}),
            });
        }
        outcome
    }
}

#[derive(Debug)]
pub struct RouteOutcome {
    pub audit: &'static str,
    pub status: Option<u16>,
    pub result: Option<Value>,
    pub error: Option<String>,
    pub receipt: Option<Value>,
}

impl RouteOutcome {
    pub fn unsafe_path(field: &str) -> Self {
        Self {
            audit: "failed",
            status: Some(422),
            result: None,
            error: Some(format!("Invalid arguments: {field} (unsafe_path_value)")),
            receipt: None,
        }
    }
}

fn refusal(status: u16, payload: &Value) -> String {
    let detail = &payload["detail"];
    if status == 422
        && let Some(issues) = detail.as_array()
    {
        let issues = issues
            .iter()
            .take(5)
            .filter(|issue| issue.is_object())
            .map(|issue| {
                let location = issue["loc"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|part| {
                        part.as_str()
                            .map_or_else(|| part.to_string(), str::to_owned)
                    })
                    .collect::<Vec<_>>()
                    .join(".");
                format!("{location} ({})", issue["type"].as_str().unwrap_or("None"))
            })
            .collect::<Vec<_>>()
            .join(", ");
        return format!("Invalid arguments: {issues}");
    }
    let text = detail
        .get("message")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .or_else(|| detail.as_str())
        .map_or_else(|| detail.to_string(), str::to_owned);
    if detail.is_null() || text.chars().count() > 2000 {
        format!("Firstout refused this request (HTTP {status})")
    } else {
        text
    }
}

pub fn receipt_fields(status: u16, payload: &Value) -> Value {
    let mut fields: Map<String, Value> = payload
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(key, value)| {
            (matches!(key.as_str(), "id" | "status" | "number")
                || key.ends_with("_id")
                || key.ends_with("_number"))
                && !matches!(key.as_str(), "vat_number" | "cipc_number")
                && (value.is_null()
                    || value.is_boolean()
                    || value.is_number()
                    || value
                        .as_str()
                        .is_some_and(|value| value.chars().count() <= 200))
        })
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    fields.insert("http_status".to_owned(), json!(status));
    Value::Object(fields)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(method: &str) -> Route {
        Route {
            method: method.to_owned(),
            path: "/api/v1/suppliers/{supplier_id}".to_owned(),
            path_fields: vec!["supplier_id".to_owned()],
            query_fields: vec![("q".to_owned(), "q".to_owned())],
        }
    }

    #[test]
    fn test_route_answers_map_to_denial_refusal_unknown_and_size_limit() {
        let read = route("GET");
        let write = route("POST");
        let denied = read.interpret(403, br#"{"detail":"You lack till.discount"}"#);
        assert_eq!(
            (denied.audit, denied.status, denied.error.as_deref()),
            ("denied", Some(403), Some(UNAVAILABLE))
        );
        for (body, detail) in [
            (
                r#"{"detail":"Owner access required"}"#,
                "Owner access required",
            ),
            (
                r#"{"detail":{"code":"kit","skus":["A"]}}"#,
                r#"{"code":"kit","skus":["A"]}"#,
            ),
            (
                r#"{"detail":{"code":"customer_credit_blocked","message":"Customer is on hold"}}"#,
                "Customer is on hold",
            ),
            ("not JSON", "Firstout refused this request (HTTP 409)"),
        ] {
            let refused = write.interpret(409, body.as_bytes());
            assert_eq!(
                (refused.audit, refused.status, refused.error.as_deref()),
                ("failed", Some(409), Some(detail))
            );
        }
        for (route, reason) in [(&read, READ_FAILED), (&write, UNKNOWN_OUTCOME)] {
            let lost = route.interpret(500, b"private");
            assert_eq!(
                (lost.audit, lost.status, lost.error.as_deref()),
                ("failed", None, Some(reason))
            );
        }
        let large = json!({"id":"42","rows":vec!["x".repeat(1024); MAX_RESULT_BYTES / 1024 + 1]})
            .to_string();
        let capped = read.interpret(200, large.as_bytes());
        assert_eq!(capped.audit, "failed");
        assert_eq!(capped.result, None);
        let size_message = capped.error.unwrap();
        assert!(size_message.contains("limit is 128 KB") && size_message.contains("filters"));
        let completed = write.interpret(200, large.as_bytes());
        assert_eq!(completed.audit, "success");
        assert_eq!(completed.result, None);
        assert_eq!(
            completed.receipt,
            Some(json!({"id":"42","http_status":200}))
        );
        assert_eq!(
            read.interpret(200, b"[1,2]").result,
            Some(json!({"items":[1,2]}))
        );
        assert_eq!(write.interpret(204, b"").result, Some(json!({})));
        assert_eq!(
            write.interpret(204, b"").receipt,
            Some(json!({"http_status":204}))
        );
        let invalid = write.interpret(
            422,
            br#"{"detail":[
            {"loc":["body","qty"],"type":"int_parsing","input":"private-value"},
            {"loc":["body","x"],"type":"extra_forbidden","input":1}
        ]}"#,
        );
        assert_eq!(invalid.status, Some(422));
        assert_eq!(
            invalid.error.as_deref(),
            Some("Invalid arguments: body.qty (int_parsing), body.x (extra_forbidden)")
        );
    }

    #[test]
    fn test_receipt_keeps_top_level_identifiers_only() {
        let payload = json!({
            "id": "7", "number": "TR-1", "status": "draft", "customer_id": "c1",
            "invoice_number": "INV-1", "paid": false, "total": 12.5, "name": "A Person",
            "email": "a@example.com", "phone": "+27 11 000 0000", "state": "Gauteng",
            "vat_number": "4000000000", "cipc_number": "2020/000000/07", "notes": null,
            "lines": [{"id": 1}], "customer": {"email": "a@example.com"}, "long_id": "x".repeat(201),
        });
        assert_eq!(
            receipt_fields(201, &payload),
            json!({
                "id":"7", "number":"TR-1", "status":"draft", "customer_id":"c1",
                "invoice_number":"INV-1", "http_status":201,
            })
        );
        assert_eq!(
            receipt_fields(
                204,
                &json!({"linked_id": null, "reference_id": true,
            "nested_id": {"id": "private"}})
            ),
            json!({"linked_id":null,"reference_id":true,"http_status":204})
        );
    }
}
