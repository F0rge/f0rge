//! The Rust API against the contract the Python API exported.
//!
//! `FIRSTOUT_CONTRACT_REPORT=1 cargo test --test it contract -- --nocapture` prints what is
//! missing and passes. Without it, anything missing fails.

use std::collections::BTreeSet;

use firstout_backend::app;
use serde_json::{Map, Value};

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
