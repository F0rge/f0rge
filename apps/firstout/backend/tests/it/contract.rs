//! The Rust API against the contract the Python API exported.
//!
//! `FIRSTOUT_CONTRACT_REPORT=1 cargo test --test it contract -- --nocapture` prints what is
//! missing and passes. Without it, anything missing fails.

use std::collections::{BTreeMap, BTreeSet};

use firstout_backend::app;
use serde_json::{Map, Value, json};

/// Schemas FastAPI generates itself, and names that only differ between the generators.
const NOT_OURS: [&str; 2] = ["HTTPValidationError", "ValidationError"];

/// The last document the Python API exported. Frozen: never regenerate it.
fn legacy() -> Value {
    serde_json::from_str(include_str!("fixtures/legacy_openapi.json")).unwrap()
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

/// The frontend's types are generated from these files, so they must be this API's contract.
#[test]
fn the_checked_in_contract_is_the_export() {
    let export = app::openapi().to_pretty_json().unwrap() + "\n";
    for file in ["openapi.json", "../frontend/openapi.json"] {
        let path = format!("{}/{file}", env!("CARGO_MANIFEST_DIR"));
        assert!(
            std::fs::read_to_string(&path).unwrap() == export,
            "{file} is out of date: run `npx nx run firstout-backend:openapi`, then `npm run codegen:api` in apps/firstout/frontend"
        );
    }
}

#[test]
fn every_legacy_operation_is_registered() {
    let (wanted, have) = (operations(&legacy()), operations(&rust()));
    let missing: Vec<String> = wanted.difference(&have).cloned().collect();
    report("operations", wanted.len(), &missing);
    let added: Vec<&String> = have.difference(&wanted).collect();
    assert!(added.is_empty(), "not in the legacy contract: {added:?}");
}

#[test]
fn browser_downloads_declare_the_actual_binary_media_type() {
    let document = rust();
    let mut missing = Vec::new();
    for (path, media) in [
        ("/api/v1/picks/{pick_id}/pdf", "application/pdf"),
        ("/api/v1/transfers/{transfer_id}/pdf", "application/pdf"),
        ("/api/v1/settings/logo", "image/jpeg"),
        ("/api/v1/skus/{sku_id}/photo", "image/jpeg"),
        (
            "/api/v1/ops-commerce/v1/products/{source_sku_id}/photo",
            "image/jpeg",
        ),
    ] {
        let content = &document["paths"][path]["get"]["responses"]["200"]["content"];
        let schema = &content[media]["schema"];
        if schema["type"] != "string"
            || schema["format"] != "binary"
            || content["application/json"].is_object()
        {
            missing.push(path);
        }
    }
    assert!(
        missing.is_empty(),
        "Expected binary downloads at {missing:?}"
    );
}

#[test]
fn account_and_webhook_responses_keep_their_json_object_shape() {
    let document = rust();
    let mut missing = Vec::new();
    for (path, method, status, list) in [
        ("/api/v1/tenant-signup/status", "get", "200", false),
        ("/api/v1/tenant-signup/preview", "post", "200", false),
        ("/api/v1/tenant-signup/me", "get", "200", false),
        ("/api/v1/tenant-signup", "post", "201", false),
        ("/api/v1/organisations/current", "get", "200", false),
        (
            "/api/v1/organisations/current/invitations",
            "get",
            "200",
            true,
        ),
        (
            "/api/v1/organisations/current/invitations",
            "post",
            "201",
            false,
        ),
        ("/api/v1/webhooks/clerk", "post", "200", false),
    ] {
        let schema = &document["paths"][path][method]["responses"][status]["content"]["application/json"]
            ["schema"];
        let item = if list {
            assert_eq!(schema["type"], "array", "{method} {path}");
            &schema["items"]
        } else {
            schema
        };
        let extras = &item["additionalProperties"];
        if item["type"] != "object" || !(extras == true || extras == &json!({})) {
            missing.push((method, path));
        }
    }
    assert!(missing.is_empty(), "Expected JSON objects at {missing:?}");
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
        props("TillSaleCreate")["price_revision"]["anyOf"][0]["pattern"],
        "^[0-9a-f]{64}$"
    );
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

/// Every parameter and every field of a request model: "post /path ?name" or "Model.field".
fn request_schemas<'a>(
    document: &'a Value,
    implemented: &BTreeSet<String>,
) -> BTreeMap<String, &'a Value> {
    let schemas = object(document, "/components/schemas");
    let mut found = BTreeMap::new();
    let mut waiting = Vec::new();
    for (path, item) in object(document, "/paths") {
        for (method, operation) in item.as_object().unwrap() {
            if !implemented.contains(&format!("{} {path}", method.to_uppercase())) {
                continue;
            }
            for parameter in operation["parameters"].as_array().into_iter().flatten() {
                let name = parameter["name"].as_str().unwrap();
                found.insert(format!("{method} {path} ?{name}"), &parameter["schema"]);
            }
            waiting.extend(references(&operation["requestBody"]));
        }
    }
    let mut seen = BTreeSet::new();
    while let Some(reference) = waiting.pop() {
        let name = reference.rsplit('/').next().unwrap();
        let Some(schema) = schemas.get(name).filter(|_| seen.insert(name)) else {
            continue;
        };
        waiting.extend(references(schema));
        for (field, property) in schema["properties"].as_object().into_iter().flatten() {
            found.insert(format!("{}.{field}", plain_name(name)), property);
        }
    }
    found
}

/// MCP clients are shown these defaults.
#[test]
fn request_defaults_are_the_legacy_ones() {
    let (old, new) = (legacy(), rust());
    let implemented = operations(&new);
    let mine = request_schemas(&new, &implemented);
    let (mut total, mut wrong) = (0, Vec::new());
    for (place, schema) in request_schemas(&old, &implemented) {
        let want = schema.get("default");
        let actual = mine.get(&place);
        let have = actual.and_then(|schema| schema.get("default"));
        if actual.is_none() && want.is_none() {
            continue;
        }
        total += usize::from(want.is_some());
        if want != have {
            wrong.push(format!("{place}: {have:?}, legacy {want:?}"));
        }
    }
    println!(
        "{total} legacy request defaults checked, {} differences",
        wrong.len()
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Bounds, lengths and patterns by type, however the two documents write "or null".
fn rules(schema: &Value) -> BTreeMap<String, BTreeMap<&str, Value>> {
    const RULES: [&str; 10] = [
        "pattern",
        "multipleOf",
        "minimum",
        "maximum",
        "exclusiveMinimum",
        "exclusiveMaximum",
        "minLength",
        "maxLength",
        "minItems",
        "maxItems",
    ];
    let mut found = BTreeMap::new();
    for alternatives in ["anyOf", "oneOf", "allOf"] {
        for choice in schema[alternatives].as_array().into_iter().flatten() {
            found.extend(rules(choice));
        }
    }
    if let Some(items) = schema.get("items") {
        found.extend(
            rules(items)
                .into_iter()
                .map(|(kind, rules)| (format!("items.{kind}"), rules)),
        );
    }
    if let Some(kind) = schema["type"].as_str() {
        let rule = |name: &'static str| {
            let value = schema.get(name)?;
            // 0 and 0.0 are the same bound.
            Some((
                name,
                value.as_f64().map_or(value.clone(), |number| json!(number)),
            ))
        };
        let own: BTreeMap<_, _> = RULES.into_iter().filter_map(rule).collect();
        if !own.is_empty() {
            found.insert(kind.to_owned(), own);
        }
    }
    found
}

/// A decimal has the same bounds, the same pattern and no step: "1e-2" is read too.
#[test]
fn decimal_string_patterns_match_the_documented_precision() {
    let (old, new) = (legacy(), rust());
    let implemented = operations(&new);
    let mine = request_schemas(&new, &implemented);
    let (mut total, mut wrong) = (0, Vec::new());
    for (place, schema) in request_schemas(&old, &implemented) {
        let want = rules(schema);
        let actual = mine.get(&place);
        if actual.is_none() && want.is_empty() {
            continue;
        }
        let have = actual.map_or_else(BTreeMap::new, |schema| rules(schema));
        total += 1;
        if want != have {
            wrong.push(format!("{place}\n    {have:?}\n    legacy {want:?}"));
        }
    }
    report("request rules", total, &wrong);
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

#[test]
fn purchasing_multipart_and_download_contract_matches_the_wire() {
    use serde_json::json;
    let (old, new) = (legacy(), rust());
    for (route, optional) in [
        ("/proformas", Some("currency")),
        ("/purchase-orders/{po_id}/land", Some("factory_currency")),
        ("/document-intake/proformas/extract", None),
        ("/document-intake/proformas/confirm", None),
    ] {
        let path = format!("/api/v1{route}");
        let body = |document: &Value| {
            let request = &document["paths"][&path]["post"]["requestBody"];
            assert_eq!(request["required"], true, "{route}");
            let schema = request["content"]["multipart/form-data"]["schema"]["$ref"]
                .as_str()
                .unwrap();
            document
                .pointer(schema.strip_prefix('#').unwrap())
                .unwrap()
                .clone()
        };
        let (old, new) = (body(&old), body(&new));
        let required = |body: &Value| -> BTreeSet<String> {
            body["required"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(required(&new), required(&old), "{route}");
        if let Some(optional) = optional {
            assert!(!required(&new).contains(optional));
            assert!(new["properties"].get(optional).is_some());
        }
        let properties = old["properties"].as_object().unwrap();
        assert_eq!(
            properties.keys().collect::<Vec<_>>(),
            new["properties"]
                .as_object()
                .unwrap()
                .keys()
                .collect::<Vec<_>>(),
            "{route}"
        );
        for (field, schema) in properties {
            let actual = &new["properties"][field];
            if schema["format"] == "binary" {
                assert_eq!(actual["type"], "string", "{route} {field}");
                assert_eq!(actual["format"], "binary", "{route} {field}");
            }
            if [
                "fx_to_zar",
                "factory_amount",
                "freight_amount",
                "clearance_amount",
            ]
            .contains(&field.as_str())
            {
                let types: BTreeSet<_> = actual["anyOf"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(|variant| variant["type"].as_str())
                    .collect();
                assert_eq!(
                    types,
                    BTreeSet::from(["number", "string"]),
                    "{route} {field}"
                );
            }
        }
    }
    assert_eq!(
        new["components"]["schemas"]["PurchaseOrderStatus"]["enum"],
        old["components"]["schemas"]["PurchaseOrderStatus"]["enum"]
    );
    for (route, attach, kinds) in [
        (
            "/purchase-orders/{po_id}/pdf",
            true,
            &["application/pdf"][..],
        ),
        (
            "/purchase-orders/{po_id}/packing-sheet",
            false,
            &["application/pdf"][..],
        ),
        (
            "/proformas/{proforma_id}/file",
            true,
            &["application/pdf", "image/jpeg", "image/png"][..],
        ),
    ] {
        let response = &new["paths"][format!("/api/v1{route}")]["get"]["responses"]["200"];
        let content = response["content"].as_object().unwrap();
        assert_eq!(
            content.keys().map(String::as_str).collect::<Vec<_>>(),
            kinds,
            "{route}"
        );
        for (kind, body) in content {
            assert_eq!(
                body["schema"],
                json!({"type": "string", "format": "binary"}),
                "{route} {kind}"
            );
        }
        assert_eq!(
            response["headers"].get("Content-Disposition").is_some(),
            attach,
            "{route}"
        );
    }
}

#[test]
fn all_24_purchasing_operations_preserve_client_request_and_response_shapes() {
    fn shape(schema: &Value) -> String {
        if let Some(model) = schema["$ref"]
            .as_str()
            .and_then(|reference| reference.rsplit('/').next())
        {
            return if model == "Quantity" {
                "number".to_owned()
            } else {
                plain_name(model).trim_end_matches('_').to_owned()
            };
        }
        let kind = schema["type"].as_str().or_else(|| {
            schema["type"]
                .as_array()?
                .iter()
                .filter_map(Value::as_str)
                .find(|kind| *kind != "null")
        });
        match kind {
            Some("array") => format!("array<{}>", shape(&schema["items"])),
            Some("string") if schema["format"] == "uuid" => "uuid".into(),
            Some(kind) => kind.into(),
            None => ["anyOf", "oneOf"]
                .iter()
                .find_map(|key| schema[key].as_array())
                .map_or_else(
                    || {
                        if schema["properties"].is_object() {
                            "object".into()
                        } else {
                            String::new()
                        }
                    },
                    |variants| {
                        variants
                            .iter()
                            .find(|v| v["type"] != "null")
                            .map_or_else(String::new, shape)
                    },
                ),
        }
    }

    let (old, new) = (legacy(), rust());
    let mut matched = 0;
    for (route, operations) in object(&old, "/paths") {
        let path = route.trim_start_matches("/api/v1/");
        if !matches!(
            path.split('/').next(),
            Some("proformas" | "purchase-orders" | "receive" | "reorder" | "document-intake")
        ) {
            continue;
        }
        for (verb, old_op) in operations.as_object().unwrap() {
            let at = format!("{verb} {route}");
            let new_op = &new["paths"][route][verb];
            assert_eq!(new_op["operationId"], old_op["operationId"], "{at}");
            let params =
                |operation: &Value| -> BTreeMap<String, Value> {
                    operation["parameters"].as_array().into_iter().flatten().map(|p| {
                    let schema = &p["schema"];
                    (p["name"].as_str().unwrap().to_owned(), serde_json::json!({
                        "in": p["in"], "required": p["required"], "shape": shape(schema),
                        "minimum": schema["minimum"], "maximum": schema["maximum"],
                    }))
                }).collect()
                };
            assert_eq!(params(new_op), params(old_op), "{at}");
            for param in new_op["parameters"].as_array().into_iter().flatten() {
                if let Some(default) = param["schema"].get("default") {
                    let old_param = old_op["parameters"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|value| value["name"] == param["name"])
                        .unwrap();
                    assert_eq!(old_param["schema"]["default"], *default, "{at}");
                }
            }
            let body = |operation: &Value| {
                let body = &operation["requestBody"];
                let media: BTreeMap<_, _> = body["content"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .map(|(name, media)| (name.clone(), shape(&media["schema"])))
                    .collect();
                (body["required"].clone(), media)
            };
            assert_eq!(body(new_op), body(old_op), "{at}");
            let success = |operation: &Value| -> BTreeMap<String, String> {
                operation["responses"]
                    .as_object()
                    .unwrap()
                    .iter()
                    .filter(|(status, _)| status.starts_with('2'))
                    .map(|(status, reply)| {
                        (
                            status.clone(),
                            shape(&reply["content"]["application/json"]["schema"]),
                        )
                    })
                    .collect()
            };
            assert_eq!(success(new_op), success(old_op), "{at}");
            if old_op["responses"].get("422").is_some() {
                let validation =
                    &new_op["responses"]["422"]["content"]["application/json"]["schema"];
                assert_eq!(shape(validation), "HTTPValidationError", "{at}");
            }
            matched += 1;
        }
    }
    assert_eq!(matched, 24);

    let models = &new["components"]["schemas"];
    assert_eq!(models["Quantity"]["type"], "number");
    for (model, fields) in [
        (
            "PurchaseOrderResponse",
            &[
                ("id", "uuid"),
                ("status", "string"),
                ("lines", "array<PoLineResponse>"),
                ("fx_to_zar", "string"),
            ][..],
        ),
        (
            "PoLineResponse",
            &[
                ("sku_id", "uuid"),
                ("qty", "number"),
                ("factory_unit_amount", "string"),
                ("unit_cost_zar", "string"),
            ][..],
        ),
        (
            "ProformaConfirmResponse",
            &[
                ("proforma", "ProformaResponse"),
                ("purchase_order", "PurchaseOrderResponse"),
            ][..],
        ),
        (
            "IntakeSkuResponse",
            &[("sku", "SkuResponse"), ("supplier_price_id", "uuid")][..],
        ),
        (
            "ReorderDraftPoResponse",
            &[("purchase_orders", "array<PurchaseOrderResponse>")][..],
        ),
    ] {
        for (field, expected) in fields {
            assert_eq!(
                shape(&models[model]["properties"][field]),
                *expected,
                "{model}.{field}"
            );
        }
    }
}

#[test]
fn vat_operation_schemas_preserve_body_presence_and_the_late_items_union() {
    let contract = rust();
    let path = "/api/v1/vat201/periods/{period_id}/lock";
    let body = &contract["paths"][path]["post"]["requestBody"];
    assert!(!body["required"].as_bool().unwrap_or(false));
    assert_eq!(
        body["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/Vat201PeriodLock"
    );
    assert_eq!(
        contract["components"]["schemas"]["Vat201PeriodLock"]["properties"]["lock_books"]["default"],
        false
    );
    let reason = &contract["components"]["schemas"]["Vat201PeriodReopen"]["properties"]["reason"];
    assert_eq!(reason["minLength"], 1);
    assert_eq!(reason["maxLength"], 512);
    let late = &contract["paths"]["/api/v1/vat201/periods/late-items"]["get"]["responses"]["200"]["content"]
        ["application/json"]["schema"]["items"];
    let types: BTreeSet<_> = late["anyOf"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["$ref"].as_str().unwrap())
        .collect();
    assert_eq!(
        types,
        BTreeSet::from([
            "#/components/schemas/LateVatDocument",
            "#/components/schemas/LateVatPurchase"
        ])
    );
}

#[test]
fn repeating_run_accepts_nullable_json_in_the_contract() {
    const POINTER: &str =
        "/paths/~1api~1v1~1repeating-invoices~1{schedule_id}~1run/post/requestBody";
    for document in [legacy(), rust()] {
        let body = document.pointer(POINTER).unwrap();
        assert_ne!(body["required"], true);
        let schema = &body["content"]["application/json"]["schema"];
        let choices = schema["anyOf"].as_array().expect("nullable JSON schema");
        assert!(choices.iter().any(|choice| choice["type"] == "null"));
        assert!(
            choices
                .iter()
                .any(|choice| choice["$ref"] == "#/components/schemas/RepeatingInvoiceRun")
        );
    }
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

/// Collect schemas by the response slot that the client actually receives.
fn response_roots<'a>(
    document: &'a Value,
    implemented: &Map<String, Value>,
) -> BTreeMap<String, &'a Value> {
    let mut roots = BTreeMap::new();
    for (path, operations) in implemented {
        for method in operations.as_object().unwrap().keys() {
            if let Some(responses) = document["paths"][path][method]["responses"].as_object() {
                for (status, response) in responses {
                    if let Some(content) = response["content"].as_object() {
                        for (media, body) in content {
                            if let Some(schema) = body.get("schema") {
                                roots.insert(format!("{method} {path} {status} {media}"), schema);
                            }
                        }
                    }
                }
            }
        }
    }
    roots
}

fn response_models<'a>(
    document: &'a Value,
    roots: &BTreeMap<String, &'a Value>,
) -> BTreeMap<&'a str, &'a Value> {
    let schemas = object(document, "/components/schemas");
    let mut pending: Vec<_> = roots
        .values()
        .flat_map(|schema| references(schema))
        .collect();
    let mut reachable = BTreeMap::new();
    while let Some(reference) = pending.pop() {
        let Some(name) = reference.strip_prefix("#/components/schemas/") else {
            continue;
        };
        if !reachable.contains_key(name)
            && let Some(schema) = schemas.get(name)
        {
            reachable.insert(name, schema);
            pending.extend(references(schema));
        }
    }
    reachable
}

fn has_response_decimal(schema: &Value) -> bool {
    const DECIMAL_PATTERN: &str = r"^(?!^[-+.]*$)[+-]?0*\d*\.?\d*$";
    match schema {
        Value::Array(items) => items.iter().any(has_response_decimal),
        Value::Object(fields) => {
            fields
                .get("pattern")
                .is_some_and(|pattern| pattern == DECIMAL_PATTERN)
                || fields.values().any(has_response_decimal)
        }
        _ => false,
    }
}

/// Compare the model references and their placement, including array and union
/// alternatives. Decimal field validity is checked separately.
fn response_model_binding(schema: &Value) -> Value {
    let Some(fields) = schema.as_object() else {
        return schema.clone();
    };
    let mut binding = Map::new();
    for (key, value) in fields {
        match key.as_str() {
            "title" | "description" | "example" | "examples" | "default" => {}
            "$ref" => {
                let reference = value.as_str().unwrap_or_default();
                let normalized = reference.strip_prefix("#/components/schemas/").map_or_else(
                    || reference.to_owned(),
                    |name| format!("#/components/schemas/{}", plain_name(name)),
                );
                binding.insert(key.clone(), json!(normalized));
            }
            "anyOf" | "oneOf" | "allOf" => {
                let mut branches: Vec<_> = value
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(response_model_binding)
                    .collect();
                branches.sort_unstable_by_key(Value::to_string);
                let label = if key == "allOf" {
                    "allOf"
                } else {
                    "alternatives"
                };
                // AnyOf and OneOf name the same alternatives for model coverage.
                // Keep both if a schema actually declares both constraints.
                let label = if binding.contains_key(label) {
                    key.as_str()
                } else {
                    label
                };
                binding.insert(label.into(), json!(branches));
            }
            "properties" | "$defs" => {
                if let Some(children) = value.as_object() {
                    let mapped: Map<_, _> = children
                        .iter()
                        .map(|(key, child)| (key.clone(), response_model_binding(child)))
                        .collect();
                    binding.insert(key.clone(), Value::Object(mapped));
                }
            }
            "items" | "additionalProperties" | "not" => {
                binding.insert(key.clone(), response_model_binding(value));
            }
            _ => {
                binding.insert(key.clone(), value.clone());
            }
        }
    }
    Value::Object(binding)
}

fn response_slot_differences(old: &Value, new: &Value) -> (usize, Vec<String>) {
    let implemented = object(new, "/paths");
    let old_roots = response_roots(old, implemented);
    let new_roots = response_roots(new, implemented);
    let keys: BTreeSet<_> = old_roots.keys().chain(new_roots.keys()).collect();
    let mut total = 0;
    let mut wrong = Vec::new();
    for slot in keys {
        let want = old_roots.get(slot).copied().unwrap_or(&Value::Null);
        let have = new_roots.get(slot).copied().unwrap_or(&Value::Null);
        if references(want).is_empty()
            && references(have).is_empty()
            && !has_response_decimal(want)
            && !has_response_decimal(have)
        {
            continue;
        }
        total += 1;
        let (want, have) = (response_model_binding(want), response_model_binding(have));
        if want != have {
            wrong.push(format!("{slot}\n    Rust {have}\n  legacy {want}"));
        }
    }
    (total, wrong)
}

#[test]
fn response_models_match_legacy_at_each_endpoint() {
    let (checked, wrong) = response_slot_differences(&legacy(), &rust());
    assert!(
        checked > 0,
        "no response-model or inline decimal slots compared"
    );
    println!(
        "response model slots: {checked} checked, {} differences",
        wrong.len()
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// FastAPI can put null in a union where Utoipa uses a type array. Collapse
/// only a bare nullable union so adjacent constraints and intersections still
/// participate in the comparison.
fn response_decimal_shape(schema: &Value) -> Value {
    for composition in ["anyOf", "oneOf"] {
        let bare = schema.as_object().is_some_and(|fields| {
            fields.keys().all(|key| {
                key == composition
                    || ["title", "description", "example", "examples", "default"]
                        .contains(&key.as_str())
            })
        });
        if bare
            && let Some(branches) = schema[composition].as_array()
            && let [first, second] = branches.as_slice()
            && let Some(base) = if first == &json!({"type": "null"}) {
                Some(second)
            } else if second == &json!({"type": "null"}) {
                Some(first)
            } else {
                None
            }
        {
            let mut shape = response_decimal_shape(base);
            shape["nullable"] = json!(true);
            return shape;
        }
    }
    let mut types: BTreeSet<&str> = match &schema["type"] {
        Value::Array(types) => types.iter().filter_map(Value::as_str).collect(),
        Value::String(kind) => BTreeSet::from([kind.as_str()]),
        _ => BTreeSet::new(),
    };
    let nullable = types.remove("null") || schema["nullable"] == true;
    let mut shape = json!({"types":types, "nullable":nullable});
    for rule in [
        "format",
        "pattern",
        "multipleOf",
        "maximum",
        "minimum",
        "exclusiveMaximum",
        "exclusiveMinimum",
        "minLength",
        "maxLength",
        "minItems",
        "maxItems",
        "enum",
    ] {
        if let Some(value) = schema.get(rule) {
            shape[rule] = value.clone();
        }
    }
    if let Some(items) = schema.get("items") {
        shape["items"] = response_decimal_shape(items);
    }
    for composition in ["oneOf", "anyOf", "allOf"] {
        if let Some(branches) = schema[composition].as_array() {
            shape[composition] =
                Value::Array(branches.iter().map(response_decimal_shape).collect());
        }
    }
    shape
}

#[derive(Default)]
struct ResponseDecimalComparison {
    fields: usize,
    defaults: usize,
    wrong_shapes: Vec<String>,
    wrong_defaults: Vec<String>,
}

fn compare_response_decimals(old: &Value, new: &Value) -> ResponseDecimalComparison {
    let implemented = object(new, "/paths");
    let old_models = response_models(old, &response_roots(old, implemented));
    let new_models = response_models(new, &response_roots(new, implemented));
    let mut comparison = ResponseDecimalComparison::default();
    for (model, expected) in &old_models {
        let actual = new_models
            .get(model)
            .or_else(|| new_models.get(plain_name(model)))
            .copied()
            .unwrap_or(&Value::Null);
        let required = |schema: &Value, field: &String| {
            schema["required"]
                .as_array()
                .is_some_and(|names| names.iter().any(|name| name == field))
        };
        let expected_props = expected["properties"].as_object();
        let actual_props = actual["properties"].as_object();
        let props: BTreeSet<_> = expected_props
            .into_iter()
            .chain(actual_props)
            .flat_map(Map::keys)
            .collect();
        for field in props {
            let want = expected_props
                .and_then(|props| props.get(field))
                .unwrap_or(&Value::Null);
            let have = actual_props
                .and_then(|props| props.get(field))
                .unwrap_or(&Value::Null);
            if !has_response_decimal(want) && !has_response_decimal(have) {
                continue;
            }
            comparison.fields += 1;
            let name = format!("{model}.{field}");
            let (want_shape, have_shape) =
                (response_decimal_shape(want), response_decimal_shape(have));
            let (want_required, have_required) =
                (required(expected, field), required(actual, field));
            if want_shape != have_shape || want_required != have_required {
                comparison.wrong_shapes.push(format!(
                    "{name}\n    Rust {have_shape} required={have_required}\n  legacy {want_shape} required={want_required}"
                ));
            }

            let (want_default, have_default) = (want.get("default"), have.get("default"));
            comparison.defaults += usize::from(want_default.is_some() || have_default.is_some());
            if want_default != have_default {
                comparison.wrong_defaults.push(format!(
                    "{name}: Rust {have_default:?}, legacy {want_default:?}"
                ));
            }
        }
    }
    for (name, schema) in new_models {
        if !old_models.keys().any(|old| plain_name(old) == name) && has_response_decimal(schema) {
            comparison
                .wrong_shapes
                .push(format!("Rust-only response decimal model {name}"));
        }
    }
    comparison
}

#[test]
fn response_decimal_fields_match_legacy() {
    let comparison = compare_response_decimals(&legacy(), &rust());
    assert!(comparison.fields > 0, "no response decimal fields compared");
    println!(
        "response decimal fields: {} checked, {} shape differences; {} defaults, {} differences",
        comparison.fields,
        comparison.wrong_shapes.len(),
        comparison.defaults,
        comparison.wrong_defaults.len()
    );
    let differences = [comparison.wrong_shapes, comparison.wrong_defaults].concat();
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

#[test]
fn response_contract_rejects_retargeting_and_incompatible_schema_changes() {
    let (old, mut changed) = (legacy(), rust());
    let json_schema = |model: &str| json!({"$ref": format!("#/components/schemas/{model}")});
    let bill = "/api/v1/bills/{bill_id}";
    changed["paths"][bill]["get"]["responses"]["200"]["content"]["application/json"]["schema"] =
        json_schema("BillListItem");
    let inline = "/api/v1/health";
    changed["paths"][inline]["get"]["responses"]["200"]["content"]["application/json"]["schema"] =
        old["components"]["schemas"]["BillResponse"]["properties"]["amount_zar"].clone();
    let rust_only = "UnexpectedResponseMoney";
    changed["components"]["schemas"][rust_only] = json!({
        "type":"object",
        "properties":{"amount":old["components"]["schemas"]["BillResponse"]["properties"]["amount_zar"]}
    });
    let bills = "/api/v1/bills";
    changed["paths"][bills]["get"]["responses"]["202"]["content"]["application/json"]["schema"] =
        json_schema(rust_only);
    let (_, bindings) = response_slot_differences(&old, &changed);
    for changed_slot in [
        format!("get {bill} 200"),
        format!("get {inline} 200"),
        format!("get {bills} 202"),
    ] {
        assert!(
            bindings
                .iter()
                .any(|error| error.starts_with(&changed_slot)),
            "{bindings:?}"
        );
    }

    let models = &mut changed["components"]["schemas"];
    models["BillResponse"]["properties"]["amount_zar"]["allOf"] = json!([{"type":"object"}]);
    models["PoLineResponse"]["properties"]["factory_unit_amount"]["type"] = json!("object");
    models["InvoiceListItem"]["properties"]["amount_credited"]["default"] = json!(0);
    models["VatControl"]["properties"]["timing"]["default"] = json!("0");
    models["PaymentResponse"]["properties"]["amount_on_account"]
        .as_object_mut()
        .unwrap()
        .remove("default");
    let checked = compare_response_decimals(&old, &changed);
    for field in [
        "BillResponse.amount_zar",
        "PoLineResponse.factory_unit_amount",
        "Rust-only response decimal model UnexpectedResponseMoney",
    ] {
        assert!(
            checked
                .wrong_shapes
                .iter()
                .any(|item| item.starts_with(field)),
            "{field}"
        );
    }
    for field in [
        "InvoiceListItem.amount_credited",
        "VatControl.timing",
        "PaymentResponse.amount_on_account",
    ] {
        assert!(
            checked
                .wrong_defaults
                .iter()
                .any(|item| item.starts_with(field)),
            "{field}"
        );
    }
}
