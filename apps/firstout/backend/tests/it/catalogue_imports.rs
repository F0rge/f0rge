//! V2-S4 catalogue CSV import.

use actix_web::http::Method;
use serde_json::{Value, json};

use crate::support::{
    Client, Response, TestApp,
    factories::{
        catalogue::ensure_category,
        skus::{id, sku, sku_path},
        stock::on_hand,
    },
    row,
};

async fn app_with_dining() -> TestApp {
    let app = TestApp::new().await;
    // SKU writes resolve category names to existing categories only.
    ensure_category(&app, "Dining");
    app
}

fn inventory_csv(our_ref: &str, name: &str, retail: &str, extra_rows: &str) -> String {
    format!("SKU,Name,Category,Retail Price\n{our_ref},{name},Dining,{retail}\n{extra_rows}")
}

fn inventory(our_ref: &str) -> String {
    inventory_csv(our_ref, "Imported table", "115.00", "")
}

/// Uploads the CSV files to `preview` or `commit`.
async fn import(client: &Client, step: &str, inventory: &str, soh: Option<&str>) -> Response {
    let mut files = vec![(
        "inventory",
        "inventory.csv",
        "text/csv",
        inventory.as_bytes(),
    )];
    files.extend(soh.map(|soh| ("soh", "soh.csv", "text/csv", soh.as_bytes())));
    client
        .request(Method::POST, &format!("/api/v1/imports/{step}"))
        .multipart(&[], &files)
        .send()
        .await
}

/// The preview must report a problem with `expected` in its message.
async fn assert_preview_error(client: &Client, inventory: &str, soh: Option<&str>, expected: &str) {
    let preview = import(client, "preview", inventory, soh).await.expect(200);
    assert_eq!(preview["ok"], false);
    let errors = preview["errors"].as_array().unwrap();
    let message = |error: &Value| error["message"].as_str().unwrap().to_lowercase();
    assert!(
        errors.iter().any(|error| message(error).contains(expected)),
        "{preview}"
    );
}

#[actix_web::test]
async fn test_commit_inventory_creates_sku() {
    let app = app_with_dining().await;
    let owner = app.owner().await;
    let our_ref = "CSV-CREATE-REF";
    let done = import(&owner, "commit", &inventory(our_ref), None).await;
    let done = done.expect(200);
    assert_eq!(done["created_skus"], 1);
    assert_eq!(done["updated_skus"], 0);
    assert_eq!(done["soh_rows"], 0);

    let listed = owner.get("/api/v1/skus").await.expect(200);
    let found = row(&listed, "our_ref", our_ref);
    let sku = owner.get(&sku_path(found)).await.expect(200);
    assert_eq!(sku["retail_inc_vat"], "115.00");
    assert!(sku["design"].as_str().unwrap().starts_with("csv:"));
    assert_eq!(sku["category"], "Dining");
    assert_eq!(sku["fabric"], "-");
}

#[actix_web::test]
async fn test_inventory_import_preserves_exact_retail_price() {
    let app = app_with_dining().await;
    let owner = app.owner().await;
    let our_ref = "CSV-EXACT-PRICE";
    for (entered, gross) in [("999.004", "999.01"), ("999.00", "999.00")] {
        let csv = inventory_csv(our_ref, "Imported table", entered, "");
        import(&owner, "commit", &csv, None).await.expect(200);
        let listed = owner.get(&format!("/api/v1/skus?q={our_ref}")).await;
        let listed = listed.expect(200);
        let sku = row(&listed, "our_ref", our_ref);
        assert_eq!(sku["retail_inc_vat"], gross);
    }
}

#[actix_web::test]
async fn test_missing_category_preview_error_commit_400() {
    let app = app_with_dining().await;
    let owner = app.owner().await;
    let csv = "SKU,Name,Retail Price\nCSV-NOCAT-REF,Table,115.00\n";
    assert_preview_error(&owner, csv, None, "category").await;
    assert_eq!(import(&owner, "commit", csv, None).await.status(), 400);
}

#[actix_web::test]
async fn test_soh_sets_on_hand_not_add() {
    let app = app_with_dining().await;
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    let our_ref = "CSV-SET-REF";
    let created = sku(our_ref)
        .with("name", "Set sofa")
        .with("opening_location_id", location_id.as_str())
        .with("opening_qty", 5)
        .with("opening_unit_cost_zar", "100.00")
        .create(&owner)
        .await;

    let csv = inventory_csv(our_ref, "Set sofa", "115.00", "");
    let soh = format!("SKU,Location,Qty,Unit Cost\n{our_ref},Kramerville,8,100.00\n");
    let done = import(&owner, "commit", &csv, Some(&soh)).await.expect(200);
    assert_eq!(done["soh_rows"], 1);
    assert_eq!(on_hand(&owner, id(&created), &location_id).await, 8.0);
}

#[actix_web::test]
async fn test_duplicate_sku_in_inventory_errors() {
    let app = app_with_dining().await;
    let owner = app.owner().await;
    let again = "CSV-DUP-REF,Second,Dining,115.00\n";
    let csv = inventory_csv("CSV-DUP-REF", "Imported table", "115.00", again);
    assert_preview_error(&owner, &csv, None, "duplicate").await;
    assert_eq!(import(&owner, "commit", &csv, None).await.status(), 400);
}

#[actix_web::test]
async fn test_unknown_location_errors() {
    let app = app_with_dining().await;
    let owner = app.owner().await;
    let csv = inventory("CSV-LOC-REF");
    let soh = "SKU,Location,Qty,Unit Cost\nCSV-LOC-REF,Narnia,2,50.00\n";
    assert_preview_error(&owner, &csv, Some(soh), "location").await;
    let commit = import(&owner, "commit", &csv, Some(soh)).await;
    assert_eq!(commit.status(), 400);
}

#[actix_web::test]
async fn test_increase_from_zero_without_cost_errors() {
    let app = app_with_dining().await;
    let owner = app.owner().await;
    let csv = inventory("CSV-NOCOST-REF");
    let soh = "SKU,Location,Qty\nCSV-NOCOST-REF,Kramerville,8\n";
    assert_preview_error(&owner, &csv, Some(soh), "unit cost").await;
    let commit = import(&owner, "commit", &csv, Some(soh)).await;
    assert_eq!(commit.status(), 400);
    assert!(commit.detail().to_lowercase().contains("unit cost"));
}

/// The whole answer, as the Python app gave it: every fault in the order of the endpoint's
/// parameters, with what FastAPI shows of a file that came where text belongs.
#[actix_web::test]
async fn catalogue_csv_lists_every_wrong_part_with_the_file_that_came_for_text() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let map = ("map.json", "application/json", br#"{"our_ref": "SKU"}"#);
    let file_as_text = |name: &str| {
        json!({
            "type": "string_type", "loc": ["body", name], "msg": "Input should be a valid string",
            "input": {
                "filename": map.0, "size": map.2.len(), "_max_mem_size": 1048576,
                "file": {"_file": {}, "_max_size": 1048576, "_rolled": false, "_TemporaryFileArgs": {
                    "mode": "w+b", "buffering": -1, "suffix": null, "prefix": null,
                    "encoding": null, "newline": null, "dir": null, "errors": null,
                }},
                "headers": {
                    "content-disposition": format!("form-data; name=\"{name}\"; filename=\"{}\"", map.0),
                    "content-type": map.1,
                },
            },
        })
    };
    let text_as_file = |name: &str| {
        json!({
            "type": "value_error", "loc": ["body", name], "input": "typed", "ctx": {"error": {}},
            "msg": "Value error, Expected UploadFile, received: <class 'str'>",
        })
    };
    let missing = json!({"type": "missing", "loc": ["body", "inventory"], "msg": "Field required", "input": null});
    for step in ["preview", "commit"] {
        let send = async |data: &[(&str, &str)], names: &[&str]| {
            let files: Vec<_> = names
                .iter()
                .map(|name| (*name, map.0, map.1, map.2.as_slice()))
                .collect();
            let request = owner.request(Method::POST, &format!("/api/v1/imports/{step}"));
            request.multipart(data, &files).send().await.expect(422)["detail"].clone()
        };
        assert_eq!(
            send(
                &[("soh", "typed"), ("inventory", "typed")],
                &["soh_map", "inventory_map"]
            )
            .await,
            json!([
                text_as_file("inventory"),
                text_as_file("soh"),
                file_as_text("inventory_map"),
                file_as_text("soh_map"),
            ])
        );
        assert_eq!(
            send(&[], &["soh_map"]).await,
            json!([missing, file_as_text("soh_map")])
        );
    }
}

#[actix_web::test]
async fn catalogue_csv_rejects_the_final_wrong_part_before_writes() {
    let app = app_with_dining().await;
    let owner = app.owner().await;
    let csv = inventory("ORDERED-PARTS");
    let soh = "SKU,Location,Qty,Unit Cost\nORDERED-PARTS,Kramerville,2,100.00\n";
    let request = |step: &str, parts: Vec<(&str, Option<&str>, &str)>| {
        let mut body = String::new();
        for (name, filename, data) in parts {
            body.push_str(&format!(
                "--ordered\r\nContent-Disposition: form-data; name=\"{name}\""
            ));
            if let Some(filename) = filename {
                body.push_str(&format!(
                    "; filename=\"{filename}\"\r\nContent-Type: text/plain"
                ));
            }
            body.push_str(&format!("\r\n\r\n{data}\r\n"));
        }
        body.push_str("--ordered--\r\n");
        owner
            .request(Method::POST, &format!("/api/v1/imports/{step}"))
            .bytes("multipart/form-data; boundary=ordered", body.into_bytes())
    };
    let inventory = ("inventory", Some("inventory.csv"), csv.as_str());
    for step in ["preview", "commit"] {
        let combined = request(step, vec![("inventory_map", Some("map.json"), "{}")])
            .send()
            .await
            .expect(422);
        assert_eq!(
            combined["detail"][0]["loc"],
            serde_json::json!(["body", "inventory"])
        );
        assert_eq!(
            combined["detail"][1]["loc"],
            serde_json::json!(["body", "inventory_map"])
        );
        for name in ["inventory_map", "soh_map"] {
            let refused = request(
                step,
                vec![
                    inventory,
                    (name, None, "{}"),
                    (name, Some("map.json"), "{}"),
                ],
            )
            .send()
            .await
            .expect(422);
            assert_eq!(
                refused["detail"][0]["loc"],
                serde_json::json!(["body", name])
            );
            assert_eq!(refused["detail"][0]["type"], "string_type");
            assert_eq!(
                refused["detail"][0]["msg"],
                "Input should be a valid string"
            );
        }
        let refused = request(
            step,
            vec![
                inventory,
                ("soh", Some("soh.csv"), soh),
                ("soh", None, "invalid"),
            ],
        )
        .send()
        .await
        .expect(422);
        assert_eq!(
            refused["detail"][0]["loc"],
            serde_json::json!(["body", "soh"])
        );
        assert_eq!(
            refused["detail"][0]["msg"],
            "Value error, Expected UploadFile, received: <class 'str'>"
        );
    }
    assert_eq!(
        owner
            .get("/api/v1/search?q=ORDERED-PARTS")
            .await
            .expect(200)["skus"],
        serde_json::json!([])
    );
    let preview = request(
        "preview",
        vec![
            inventory,
            ("soh", Some("soh.csv"), soh),
            ("soh", None, ""),
            ("inventory_map", Some("map.json"), "invalid"),
            ("inventory_map", None, ""),
        ],
    )
    .send()
    .await
    .expect(200);
    assert_eq!(preview["ok"], true);
    assert_eq!(preview["soh"], Value::Null);
    let commit = request(
        "commit",
        vec![inventory, ("soh", Some("soh.csv"), soh), ("soh", None, "")],
    )
    .send()
    .await
    .expect(200);
    assert_eq!(commit["created_skus"], 1);
    assert_eq!(commit["soh_rows"], 0);
    let listed = owner
        .get("/api/v1/search?q=ORDERED-PARTS")
        .await
        .expect(200);
    assert_eq!(listed["skus"][0]["available"], 0.0);
    let applied = request(
        "commit",
        vec![
            inventory,
            ("soh", None, "invalid"),
            ("soh", Some("soh.csv"), soh),
        ],
    )
    .send()
    .await
    .expect(200);
    assert_eq!(applied["soh_rows"], 1);
    let listed = owner
        .get("/api/v1/search?q=ORDERED-PARTS")
        .await
        .expect(200);
    assert_eq!(listed["skus"][0]["available"], 2.0);
}

#[actix_web::test]
async fn underscores_cannot_hide_spaces_in_stock_quantities() {
    let app = app_with_dining().await;
    let owner = app.owner().await;
    let csv = inventory("STOCK-DECIMAL");
    let soh =
        |qty: &str| format!("SKU,Location,Qty,Unit Cost\nSTOCK-DECIMAL,Kramerville,{qty},100.00\n");
    let message = "Quantity must be finite with at most 4 decimal places and 10 integer digits";
    for token in ["_ 1", "1 _"] {
        let stock = soh(token);
        let preview = import(&owner, "preview", &csv, Some(&stock))
            .await
            .expect(200);
        assert_eq!(preview["ok"], false, "{preview}");
        assert_eq!(preview["errors"][0]["file"], "soh");
        assert_eq!(preview["errors"][0]["row"], 2);
        assert_eq!(preview["errors"][0]["message"], message);
        let refused = import(&owner, "commit", &csv, Some(&stock))
            .await
            .expect(400);
        assert_eq!(refused["detail"], message);
        let listed = owner.get("/api/v1/skus?q=STOCK-DECIMAL").await.expect(200);
        assert_eq!(listed, serde_json::json!([]));
    }
    let done = import(&owner, "commit", &csv, Some(&soh("١_٢.٥٠")))
        .await
        .expect(200);
    assert_eq!(done["created_skus"], 1);
    assert_eq!(done["soh_rows"], 1);
}

#[actix_web::test]
async fn catalogue_csv_accepts_python_decimal_and_carton_digits() {
    let app = app_with_dining().await;
    let owner = app.owner().await;
    let csv = "SKU,Name,Category,Retail Price,Carton Count\nPYTHON-DIGITS,Unicode table,Dining,١_١٥.٠٠,1٢\n";
    import(&owner, "commit", csv, None).await.expect(200);
    let rows = owner.get("/api/v1/skus?q=PYTHON-DIGITS").await.expect(200);
    let item = row(&rows, "our_ref", "PYTHON-DIGITS");
    assert_eq!(item["carton_count"], 12);
    assert_eq!(item["retail_inc_vat"], "115.00");
}

// Compare the accepted JSON shapes. The exporters express nullable scalars either as a
// type array or a union with null. Numeric formats and descriptions are annotations.
fn import_schema(document: &Value, schema: &Value) -> Value {
    use serde_json::json;

    if let Some(reference) = schema["$ref"].as_str() {
        return import_schema(
            document,
            document
                .pointer(reference.strip_prefix('#').unwrap())
                .unwrap(),
        );
    }
    let Some(fields) = schema.as_object() else {
        return schema.clone();
    };
    let mut fields = fields.clone();
    for key in ["title", "description"] {
        fields.remove(key);
    }
    if fields.get("propertyNames") == Some(&json!({"type":"string"})) {
        fields.remove("propertyNames");
    }
    if fields
        .get("format")
        .and_then(Value::as_str)
        .is_some_and(|format| matches!(format, "int32" | "int64" | "float" | "double"))
    {
        fields.remove("format");
    }
    if let Some(Value::Array(types)) = fields.get("type") {
        let options: Vec<_> = types
            .iter()
            .map(|kind| {
                if kind == "null" {
                    json!({"type":"null"})
                } else {
                    let mut branch = fields.clone();
                    branch.insert("type".to_owned(), kind.clone());
                    import_schema(document, &Value::Object(branch))
                }
            })
            .collect();
        return json!({"anyOf":options});
    }
    if let Some(variants) = fields.remove("oneOf") {
        assert!(
            variants
                .as_array()
                .unwrap()
                .iter()
                .any(|schema| schema["type"] == "null")
        );
        fields.insert("anyOf".into(), variants);
    }
    for key in ["properties", "additionalProperties", "items"] {
        let Some(value) = fields.get_mut(key) else {
            continue;
        };
        if key == "properties" {
            for item in value.as_object_mut().unwrap().values_mut() {
                *item = import_schema(document, item);
            }
        } else {
            *value = import_schema(document, value);
        }
    }
    if let Some(items) = fields.get_mut("anyOf").and_then(Value::as_array_mut) {
        for item in items {
            *item = import_schema(document, item);
        }
    }
    if let Some(required) = fields.get_mut("required").and_then(Value::as_array_mut) {
        required.sort_by(|left, right| left.as_str().cmp(&right.as_str()));
    }
    // Both exporters describe zero with either an integer or a floating-point JSON number.
    for key in ["default", "minimum"] {
        if fields.get(key).and_then(Value::as_f64) == Some(0.0) {
            fields.insert(key.into(), json!(0));
        }
    }
    Value::Object(fields)
}

#[test]
fn imports_contract_keeps_validation_responses_and_query_constraints() {
    let old: Value = serde_json::from_str(include_str!("fixtures/legacy_openapi.json")).unwrap();
    let new = serde_json::to_value(firstout_backend::app::openapi()).unwrap();
    for (method, path) in [
        ("get", "/api/v1/audit/events"),
        ("get", "/api/v1/customers/{customer_id}/addresses"),
        ("get", "/api/v1/customers/{customer_id}/contacts"),
        ("get", "/api/v1/history/purchases"),
        ("get", "/api/v1/history/sales"),
        ("post", "/api/v1/imports/commit"),
        ("post", "/api/v1/imports/preview"),
        ("get", "/api/v1/search"),
        ("post", "/api/v1/skus/curated-catalogue"),
        ("get", "/api/v1/stock/by-bin"),
        ("get", "/api/v1/supplier-prices"),
        ("get", "/api/v1/suppliers/{supplier_id}/addresses"),
        ("get", "/api/v1/suppliers/{supplier_id}/contacts"),
    ] {
        let (old_document, new_document) = (&old, &new);
        let (old, new) = (&old["paths"][path][method], &new["paths"][path][method]);
        assert_eq!(old["operationId"], new["operationId"], "{method} {path}");
        assert_eq!(
            old["responses"]["422"], new["responses"]["422"],
            "{method} {path}"
        );
        assert_eq!(old["requestBody"], new["requestBody"], "{method} {path}");
        let schema = |document: &Value, operation: &Value, status: &str| {
            import_schema(
                document,
                &operation["responses"][status]["content"]["application/json"]["schema"],
            )
        };
        assert_eq!(
            schema(old_document, old, "200"),
            schema(new_document, new, "200"),
            "{method} {path} success schema"
        );
        let parameters = |operation: &Value| operation["parameters"].as_array().map_or(0, Vec::len);
        assert_eq!(parameters(old), parameters(new), "{method} {path}");
        for parameter in old["parameters"].as_array().into_iter().flatten() {
            let actual = new["parameters"]
                .as_array()
                .unwrap()
                .iter()
                .find(|candidate| {
                    candidate["name"] == parameter["name"] && candidate["in"] == parameter["in"]
                })
                .unwrap();
            assert_eq!(parameter["required"], actual["required"], "{path}");
            assert_eq!(
                import_schema(old_document, &parameter["schema"]),
                import_schema(new_document, &actual["schema"]),
                "{method} {path} parameter {}",
                parameter["name"]
            );
        }
    }
}
