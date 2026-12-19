//! The Rust API against the contract the Python API exported.
//!
//! `FIRSTOUT_CONTRACT_REPORT=1 cargo test --test it contract -- --nocapture` prints what is
//! missing and passes. Without it, anything missing fails.

use std::collections::{BTreeMap, BTreeSet};

use firstout_backend::app;
use serde_json::{Map, Value, json};

/// Schemas FastAPI generates itself, and names that only differ between the generators.
const NOT_OURS: [&str; 2] = ["HTTPValidationError", "ValidationError"];

fn legacy() -> Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/openapi.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn rust() -> Value {
    serde_json::to_value(app::openapi()).unwrap()
}

fn object<'a>(document: &'a Value, pointer: &str) -> &'a Map<String, Value> {
    document
        .pointer(pointer)
        .and_then(Value::as_object)
        .unwrap_or_else(|| panic!("no {pointer}"))
}

fn report(what: &str, total: usize, missing: &[String]) {
    println!(
        "{what}: {} of {total} done, {} missing",
        total - missing.len(),
        missing.len()
    );
    for item in missing {
        println!("  {item}");
    }
    if std::env::var_os("FIRSTOUT_CONTRACT_REPORT").is_none() {
        assert!(
            missing.is_empty(),
            "{} {what} missing. FIRSTOUT_CONTRACT_REPORT=1 lists them",
            missing.len()
        );
    }
}

fn operations(document: &Value) -> BTreeSet<String> {
    let methods = ["get", "put", "post", "delete", "patch"];
    object(document, "/paths")
        .iter()
        .flat_map(|(path, item)| {
            let known = item
                .as_object()
                .unwrap()
                .keys()
                .filter(|key| methods.contains(&key.as_str()));
            known.map(move |method| format!("{} {path}", method.to_uppercase()))
        })
        .collect()
}

#[test]
fn every_legacy_operation_is_registered() {
    let (wanted, have) = (operations(&legacy()), operations(&rust()));
    let missing: Vec<String> = wanted.difference(&have).cloned().collect();
    report("operations", wanted.len(), &missing);
    let added: Vec<&String> = have.difference(&wanted).collect();
    assert!(added.is_empty(), "not in the legacy contract: {added:?}");
}

/// Where an operation exists in both, its ID, parameters and success status match.
#[test]
fn operations_in_both_contracts_agree() {
    let (old, new) = (legacy(), rust());
    let summary = |operation: &Value| -> (Value, BTreeSet<String>, BTreeSet<String>) {
        let parameters = operation["parameters"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let parameters = parameters
            .iter()
            .map(|item| format!("{} {} {}", item["in"], item["name"], item["required"]));
        let statuses = operation["responses"]
            .as_object()
            .into_iter()
            .flat_map(Map::keys);
        let success = statuses
            .filter(|status| status.starts_with(['2', '3']))
            .cloned();
        (
            operation["operationId"].clone(),
            parameters.collect(),
            success.collect(),
        )
    };
    let mut wrong = Vec::new();
    for (path, item) in object(&new, "/paths") {
        for (method, operation) in item.as_object().unwrap() {
            let (mine, legacy) = (summary(operation), summary(&old["paths"][path][method]));
            if mine != legacy {
                wrong.push(format!(
                    "{method} {path}\n  rust   {mine:?}\n  legacy {legacy:?}"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn shared_operations_document_the_legacy_validation_response() {
    let (old, new) = (legacy(), rust());
    let response = |operation: &Value| operation["responses"]["422"].clone();
    let mut missing = Vec::new();
    for (path, item) in object(&new, "/paths") {
        for (method, operation) in item.as_object().unwrap() {
            if response(operation) != response(&old["paths"][path][method]) {
                missing.push(format!("{method} {path}"));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "validation response differs: {missing:?}"
    );
    let schemas = object(&new, "/components/schemas");
    let detail = &schemas["HTTPValidationError"]["properties"]["detail"];
    assert_eq!(detail["type"], "array");
    assert_eq!(
        detail["items"]["$ref"],
        "#/components/schemas/ValidationError"
    );
    let issue = &schemas["ValidationError"];
    assert_eq!(issue["required"], json!(["loc", "msg", "type"]));
    assert_eq!(
        issue["properties"]["loc"]["items"]["anyOf"],
        json!([{"type":"string"}, {"type":"integer"}])
    );
    assert_eq!(issue["properties"]["ctx"]["type"], "object");
    assert!(issue["properties"].get("input").is_some());
}

#[test]
fn shared_input_schemas_expose_decoder_types_and_constraints() {
    let doc = rust();
    let schemas = object(&doc, "/components/schemas");
    let props = |model: &str| &schemas[model]["properties"];
    let decimal = &props("JournalLineCreate")["debit_zar"]["anyOf"];
    assert_eq!(decimal[0]["type"], "number");
    assert_eq!(decimal[1]["type"], "string");
    assert_eq!(props("JournalCreate")["memo"]["anyOf"][0]["maxLength"], 512);
    assert_eq!(props("JournalCreate")["lines"]["minItems"], 2);
    assert_eq!(props("SalesStaffCreate")["name"]["minLength"], 1);
    assert_eq!(props("SalesStaffCreate")["name"]["maxLength"], 120);
    assert_eq!(schemas["SalesStaffCreate"]["additionalProperties"], false);
    assert_eq!(
        props("SalesStaffCreate")["commission_rate"]["anyOf"][0]["minimum"],
        0
    );
    assert_eq!(
        props("SalesStaffCreate")["commission_rate"]["anyOf"][0]["maximum"],
        100
    );
    let params = doc["paths"]["/api/v1/journals"]["get"]["parameters"]
        .as_array()
        .unwrap();
    let limit = params
        .iter()
        .find(|parameter| parameter["name"] == "limit")
        .unwrap();
    assert_eq!(limit["schema"]["minimum"], 1);
    assert_eq!(limit["schema"]["maximum"], 100);
}

#[test]
fn decimal_string_patterns_match_the_documented_precision() {
    let (old, new) = (legacy(), rust());
    for (model, property) in [
        ("SalesStaffCreate", "commission_rate"),
        ("SalesStaffUpdate", "commission_rate"),
        ("JournalLineCreate", "debit_zar"),
        ("StocktakeLineCountUpdate", "counted_qty"),
    ] {
        let path = format!("/components/schemas/{model}/properties/{property}");
        let pattern = |doc: &Value| {
            let mut candidates = vec![doc.pointer(&path).unwrap()];
            while let Some(schema) = candidates.pop() {
                if let Some(items) = schema["anyOf"].as_array() {
                    candidates.extend(items);
                }
                if schema["type"] == "string" {
                    return schema["pattern"].clone();
                }
            }
            panic!("missing string alternative at {path}");
        };
        let legacy = pattern(&old);
        let legacy = legacy.as_str().unwrap();
        // The constrained Pydantic expression leaves its integer alternative open
        // to prefix matches. Require the complete value in the exported pattern.
        let expected = if legacy.ends_with('$') {
            legacy.to_owned()
        } else {
            format!("{legacy}$")
        };
        assert_eq!(pattern(&new), expected, "{path}");
    }
}

/// Pydantic splits a model that differs between input and output; Rust has one name each.
fn plain_name(name: &str) -> &str {
    name.trim_end_matches("-Input").trim_end_matches("-Output")
}

#[test]
fn every_legacy_schema_exists() {
    let (old, new) = (legacy(), rust());
    let have = object(&new, "/components/schemas");
    let wanted: Vec<&String> = object(&old, "/components/schemas")
        .keys()
        // Multipart bodies are named after the route, not after a model.
        .filter(|name| !name.starts_with("Body_") && !NOT_OURS.contains(&name.as_str()))
        .collect();
    let missing: Vec<String> = wanted
        .iter()
        .filter(|name| !have.contains_key(plain_name(name)) && !have.contains_key(**name))
        .map(|name| (*name).clone())
        .collect();
    report("schemas", wanted.len(), &missing);
}

/// A model that exists must have the legacy fields, and the same ones required: the
/// frontend's types are generated from both.
#[test]
fn schemas_in_both_contracts_have_the_same_fields() {
    let (old, new) = (legacy(), rust());
    let have = object(&new, "/components/schemas");
    let mut wrong = Vec::new();
    for (name, schema) in object(&old, "/components/schemas") {
        let Some(mine) = have.get(name).or_else(|| have.get(plain_name(name))) else {
            continue;
        };
        let fields = |schema: &Value| -> BTreeSet<String> {
            schema["properties"]
                .as_object()
                .map(|fields| fields.keys().cloned().collect())
                .unwrap_or_default()
        };
        let required = |schema: &Value| -> BTreeSet<String> {
            let names = schema["required"].as_array().cloned().unwrap_or_default();
            names
                .iter()
                .filter_map(|name| name.as_str().map(str::to_owned))
                .collect()
        };
        if fields(schema) != fields(mine) {
            wrong.push(format!(
                "{name}: fields {:?}, legacy {:?}",
                fields(mine),
                fields(schema)
            ));
        } else if required(schema) != required(mine) {
            wrong.push(format!(
                "{name}: requires {:?}, legacy {:?}",
                required(mine),
                required(schema)
            ));
        }
        if schema["enum"] != mine["enum"] {
            wrong.push(format!(
                "{name}: values {}, legacy {}",
                mine["enum"], schema["enum"]
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Every `$ref` below `value`.
fn references(value: &Value) -> Vec<&str> {
    match value {
        Value::Array(items) => items.iter().flat_map(references).collect(),
        Value::Object(fields) => {
            let own = fields.get("$ref").and_then(Value::as_str);
            own.into_iter()
                .chain(fields.values().flat_map(references))
                .collect()
        }
        _ => Vec::new(),
    }
}

/// A type generator stops at a reference to nothing.
#[test]
fn every_reference_in_the_document_resolves() {
    let document = rust();
    let broken: BTreeSet<&str> = references(&document)
        .into_iter()
        .filter(|reference| {
            let pointer = reference.strip_prefix('#');
            pointer.is_none_or(|pointer| document.pointer(pointer).is_none())
        })
        .collect();
    assert!(broken.is_empty(), "{broken:?}");
}

/// In a request FastAPI writes a `Literal[...]` in place, and refuses a wrong value with
/// another error type than a real enum's. So an enum here that the Python does not name is a
/// `text_enum!` that lacks `: Literal`.
#[test]
fn an_enum_that_requests_name_is_a_legacy_schema() {
    let (old, new) = (legacy(), rust());
    let (known, schemas) = (
        object(&old, "/components/schemas"),
        object(&new, "/components/schemas"),
    );
    let known: BTreeSet<&str> = known.keys().map(|name| plain_name(name)).collect();
    // Where each was seen first.
    let mut sent: BTreeMap<&str, String> = BTreeMap::new();
    let mut waiting: Vec<(&Value, String)> = Vec::new();
    for (path, item) in object(&new, "/paths") {
        for (method, operation) in item.as_object().unwrap() {
            for part in ["parameters", "requestBody"] {
                waiting.push((&operation[part], format!("{method} {path}")));
            }
        }
    }
    while let Some((value, place)) = waiting.pop() {
        for reference in references(value) {
            let name = reference.rsplit('/').next().unwrap();
            if !sent.contains_key(name) {
                sent.insert(name, place.clone());
                if let Some(schema) = schemas.get(name) {
                    waiting.push((schema, format!("{place} in {name}")));
                }
            }
        }
    }
    let is_enum = |name: &str| schemas.get(name).is_some_and(|it| it.get("enum").is_some());
    sent.retain(|name, _| is_enum(name));
    assert!(sent.contains_key("AccountType"));
    sent.retain(|name, _| !known.contains(name));
    assert!(sent.is_empty(), "{sent:#?}");
}

/// What a client of the storefront routes can rely on beyond field names. Every value is also
/// in the Python document, where a nullable field wraps it in `anyOf`.
#[test]
fn storefront_schemas_keep_the_legacy_limits() {
    let (old, new) = (legacy(), rust());
    let mut wrong = Vec::new();
    for (path, limit) in [
        (
            "OpsMadeToOrderOfferResponse/properties/capacity/minimum",
            json!(0),
        ),
        (
            "OpsMadeToOrderOfferResponse/properties/min_lead_time_days/minimum",
            json!(1),
        ),
        (
            "OpsMadeToOrderOfferResponse/properties/max_lead_time_days/minimum",
            json!(1),
        ),
        (
            "OpsProductResponse/properties/options/additionalProperties/type",
            json!("string"),
        ),
        (
            "OpsProductResponse/properties/shop_subcategory/minLength",
            json!(1),
        ),
        (
            "OpsProductResponse/properties/shop_subcategory/maxLength",
            json!(64),
        ),
        (
            "StorefrontCheckoutSafetyResponse/properties/paid_recovery_retained/enum",
            json!([true]),
        ),
        (
            "StorefrontFulfillmentEvent/additionalProperties",
            json!(false),
        ),
        (
            "StorefrontFulfillmentEvent/properties/external_order_id/minLength",
            json!(1),
        ),
        (
            "StorefrontFulfillmentEvent/properties/external_order_id/maxLength",
            json!(255),
        ),
        (
            "StorefrontFulfillmentEvent/properties/revision/exclusiveMinimum",
            json!(0),
        ),
        (
            "StorefrontRefundCommand/properties/allocation/additionalProperties/type",
            json!("integer"),
        ),
        (
            "StorefrontRefundProviderEvent/additionalProperties",
            json!(false),
        ),
        (
            "StorefrontRefundProviderEvent/properties/canonical_sha256/pattern",
            json!("^[a-f0-9]{64}$"),
        ),
        (
            "StorefrontRefundResponse/properties/allocation/additionalProperties/type",
            json!("integer"),
        ),
        (
            "StorefrontRefundResponse/properties/selected_lines/additionalProperties/type",
            json!("integer"),
        ),
    ] {
        let at = |document: &Value, path: &str| {
            let place = format!("/components/schemas/{path}");
            document.pointer(&place).cloned().unwrap_or_default()
        };
        let python = match path.rsplit_once('/').unwrap() {
            (field, "enum") => json!([at(&old, &format!("{field}/const"))]),
            (field, limit) if at(&old, path).is_null() => {
                at(&old, &format!("{field}/anyOf/0/{limit}"))
            }
            _ => at(&old, path),
        };
        let same =
            |value: &Value| *value == limit || value.is_f64() && value.as_f64() == limit.as_f64();
        assert!(same(&python), "{path}: the Python says {python}");
        let rust = at(&new, path);
        if !same(&rust) {
            wrong.push(format!("{path}: {rust}, not {limit}"));
        }
    }
    let shared = object(&new, "/components/schemas").contains_key("BTreeMap");
    assert!(!shared, "a map is written inline, not under a shared name");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
