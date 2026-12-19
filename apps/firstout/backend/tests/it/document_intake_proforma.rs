//! Supplier proforma reading: match, review, guided SKU, purchase order.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        catalogue::ensure_category,
        document_intake::{
            confirm_proforma, extract, flagged, model_answers, read_proforma, review,
        },
        ledger::list,
        parties::create_party,
        purchase_orders::{ORDERS, file_proforma, loose_line},
        rows::insert,
        skus::sku,
        values::text,
    },
    row,
};

/// What the model was asked to read: the parts after the instruction, as (type, part).
#[track_caller]
fn document_parts(app: &TestApp) -> Vec<(String, Value)> {
    let requests = app.fakes().documents.requests();
    assert_eq!(requests.len(), 1);
    let parts = list(&requests[0]["messages"][1]["content"]);
    assert!(text(&parts[0]["text"]).starts_with("This is a supplier proforma."));
    let sent = parts[1..].iter();
    sent.map(|part| (text(&part["type"]).to_owned(), part.clone()))
        .collect()
}

/// Python's `prepare_document` decides what goes to the model: the text of a page that has
/// one, and then not the file.
#[actix_web::test]
async fn test_sample_proforma_pdf_has_a_text_layer() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    review(&app, &owner, &read_proforma()).await;

    let parts = document_parts(&app);
    assert_eq!(parts.len(), 1, "{parts:?}");
    let (kind, part) = &parts[0];
    assert_eq!(kind, "text");
    let words = text(&part["text"]);
    let letters = words.chars().filter(|letter| letter.is_alphanumeric());
    assert!(letters.count() >= 80, "{words}");
    assert!(words.contains("PF-2041"), "{words}");
    assert!(words.contains("CUSH-RED"), "{words}");
}

#[actix_web::test]
async fn test_photo_is_prepared_for_vision() {
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\
        \x08\x02\x00\x00\x00\x90wS\xde\x00\x00\x00\x0cIDATx\x9cc\x00\x01\
        \x00\x00\x05\x00\x01\r\n-\xb4\x00\x00\x00\x00IEND\xaeB`\x82";
    let app = TestApp::new().await;
    let owner = app.owner().await;
    model_answers(&app, &read_proforma());
    extract(&owner, "scan.png", "image/png", PNG)
        .await
        .expect(200);

    let parts = document_parts(&app);
    assert_eq!(parts.len(), 1, "{parts:?}");
    let (kind, part) = &parts[0];
    assert_eq!(kind, "image_url");
    let url = text(&part["image_url"]["url"]);
    assert!(url.starts_with("data:image/png;base64,"), "{url}");
}

/// The sample with other lines, read from a supplier with this name, VAT number and address.
fn document(supplier: Value, lines: Value) -> Value {
    let mut document = read_proforma();
    document["supplier"] = supplier;
    document["lines"] = lines;
    document
}

#[actix_web::test]
async fn test_net_unit_applies_percent_discount() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let line = json!({"description": "Cushion", "unit_price": "160.00", "qty": "4",
                      "discount_percent": "10", "discount_amount": null});
    let read = document(json!({"name": "Cape Textile"}), json!([line]));
    let body = review(&app, &owner, &read).await;
    assert_eq!(body["lines"][0]["net_unit_price"], "144.0000");
}

#[actix_web::test]
async fn test_supplier_match_prefers_vat_number() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = insert(
        &app,
        "suppliers",
        json!({"name": "Cape Textile Co", "vat_number": "4987654321", "address": "12 Main Road"}),
    );
    let printed = json!({"name": "Cape Textile", "vat_number": "498 765 4321",
                         "address": "Cape Town"});
    let body = review(&app, &owner, &document(printed, json!([]))).await;
    let chosen = &body["supplier"];
    assert_eq!(chosen["supplier_id"], supplier);
    assert_eq!(chosen["confidence"], 1.0);
    assert!(text(&chosen["reason"]).contains("VAT number"), "{chosen}");
}

#[actix_web::test]
async fn test_sku_match_order_is_supplier_code_then_barcode_then_description() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = insert(&app, "suppliers", json!({"name": "Cape Textile Co"}));
    let red = insert(
        &app,
        "skus",
        json!({"our_ref": "VEL-RED", "our_barcode": "BAR-RED", "name": "Something else",
               "design": "Red", "fabric": "Linen"}),
    );
    let navy = insert(
        &app,
        "skus",
        json!({"our_ref": "VEL-NAV", "our_barcode": "BAR-NAV", "name": "Navy linen cushion 45cm",
               "design": "Navy", "fabric": "Linen"}),
    );
    insert(
        &app,
        "sku_supplier_prices",
        json!({"sku_id": red, "supplier_id": supplier, "supplier_sku": "CUSH-RED"}),
    );
    let line = |code: &str, description: &str, qty: &str, price: &str| json!({"supplier_code": code, "description": description, "qty": qty, "unit_price": price});
    let lines = json!([
        line("cush-red", "Red linen cushion 45cm", "10", "145"),
        line("BAR-NAV", "Other", "1", "1"),
        line("UNKNOWN", "Navy linen cushion 45cm", "4", "160"),
    ]);
    let read = document(json!({"name": "Cape Textile Co"}), lines);
    let body = review(&app, &owner, &read).await;
    assert_eq!(body["supplier"]["supplier_id"], supplier);

    let matches = [0, 1, 2].map(|line| &body["lines"][line]["match"]);
    for (found, (sku_id, reason)) in matches.into_iter().zip([
        (&red, "Supplier product code"),
        (&navy, "Barcode"),
        (&navy, "Description"),
    ]) {
        assert_eq!(found["sku_id"], **sku_id, "{found}");
        assert!(text(&found["reason"]).contains(reason), "{found}");
    }
    assert_eq!(matches[0]["confidence"], 1.0);
    assert!(matches[2]["confidence"].as_f64().unwrap() < 0.9);
}

#[actix_web::test]
async fn test_extract_does_not_save_and_flags_review() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let before = owner.get("/api/v1/proformas").await.expect(200);
    let body = review(&app, &owner, &read_proforma()).await;
    assert_eq!(body["document_number"], "PF-2041");
    assert_eq!(body["supplier"].get("supplier_id"), Some(&Value::Null));
    assert_eq!(body["supplier"]["confidence"].as_f64(), Some(0.0));
    assert_eq!(body["usage"]["model"], "test/mock");
    assert!(flagged(&body["lines"][0], "unmatched_sku"));
    assert_eq!(
        body["payment_terms"],
        "50% deposit, balance before dispatch"
    );
    let after = owner.get("/api/v1/proformas").await;
    assert_eq!(after.json(), before);
    let orders = owner.get(ORDERS).await;
    assert_eq!(orders.json()["total"], 0);
}

/// A SKU made from a line of the document, with the supplier's code and price.
async fn intake_sku(client: &Client, supplier_id: &str, code: &str, sku: Value) -> Value {
    let mut body = sku;
    body["supplier_ref"] = json!(code);
    body["supplier_id"] = json!(supplier_id);
    body["supplier_sku"] = json!(code);
    let path = "/api/v1/document-intake/skus";
    client.post(path, body).await.expect(200)
}

#[actix_web::test]
async fn test_extract_matches_supplier_vat_and_supplier_code() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = json!({
        "name": "Cape Textile Co",
        "default_currency": "ZAR",
        "vat_number": "498 765 4321",
        "address": "12 Main Road, Cape Town",
    });
    let supplier = create_party(&owner, "suppliers", supplier).await;
    assert_eq!(supplier["vat_number"], "4987654321");

    sku("VEL-RED")
        .with("our_barcode", "BAR-RED")
        .with("name", "Red cushion")
        .with("design", "Red block")
        .with("fabric", "Linen")
        .create(&owner)
        .await;
    let priced = json!({
        "our_ref": "VEL-RED-2",
        "our_barcode": "BAR-RED-2",
        "name": "Red cushion priced",
        "design": "Red priced",
        "fabric": "Linen",
        "latest_price": "145.00",
    });
    let priced = intake_sku(&owner, text(&supplier["id"]), "CUSH-RED", priced).await;

    let body = review(&app, &owner, &read_proforma()).await;
    assert_eq!(body["supplier"]["supplier_id"], supplier["id"]);
    assert_eq!(body["supplier"]["confidence"], 1.0);
    let red = &body["lines"][0];
    assert_eq!(red["match"]["sku_id"], priced["sku"]["id"]);
    assert_eq!(red["match"]["confidence"], 1.0);
    assert_eq!(red["net_unit_price"], "145.0000");
    let navy = &body["lines"][1];
    assert_eq!(navy["net_unit_price"], "144.0000");
    assert!(flagged(navy, "unmatched_sku"));
    assert!(!flagged(&body, "totals_mismatch"));
}

#[actix_web::test]
async fn test_totals_mismatch_is_flagged() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let mut bad = read_proforma();
    bad["total"] = json!("9999.00");
    let body = review(&app, &owner, &bad).await;
    let mismatch = row(&body["flags"], "code", "totals_mismatch");
    let message = text(&mismatch["message"]).to_lowercase();
    assert!(message.contains("do not add up"), "{message}");
}

#[actix_web::test]
async fn test_guided_sku_hint_and_confirm_creates_open_po() {
    const SUGGESTIONS: &str = "/api/v1/document-intake/sku-suggestions";
    let app = TestApp::new().await;
    let owner = app.owner().await;
    // The hint is matched to an existing category; intake never creates one.
    ensure_category(&app, "Soft Furnishings");

    let bare = json!({
        "description": "Red linen cushion 45cm",
        "supplier_code": "CUSH-RED",
        "unit_price": "145.00",
    });
    let bare = owner.post(SUGGESTIONS, bare).await.expect(200);
    assert_eq!(bare["source"], "document");
    assert_eq!(bare.get("category"), Some(&Value::Null));
    assert_eq!(bare["fabric"], "Unspecified");

    model_answers(
        &app,
        &json!({
            "name": "Navy linen cushion",
            "design": "Navy cushion",
            "fabric": "Linen",
            "category": "Soft Furnishings",
        }),
    );
    let hinted = json!({
        "description": "Navy linen cushion 45cm",
        "supplier_code": "CUSH-NAV",
        "unit_price": "144.00",
        "hint": "these are all cushions, use category Soft Furnishings",
    });
    let hinted = owner.post(SUGGESTIONS, hinted).await.expect(200);
    assert_eq!(hinted["source"], "model");
    assert_eq!(hinted["category"], "Soft Furnishings");
    assert_eq!(hinted["name"], "Navy linen cushion");

    let supplier = json!({"name": "Cape Textile Co", "default_currency": "ZAR",
                          "vat_number": "4987654321"});
    let supplier = create_party(&owner, "suppliers", supplier).await;
    let supplier_id = text(&supplier["id"]);
    let red = json!({
        "our_ref": bare["our_ref"],
        "our_barcode": bare["our_barcode"],
        "name": "Red linen cushion",
        "design": "Red cushion",
        "fabric": "Linen",
        "latest_price": "145.00",
    });
    let red = intake_sku(&owner, supplier_id, "CUSH-RED", red).await;
    let navy = json!({
        "our_ref": hinted["our_ref"],
        "our_barcode": hinted["our_barcode"],
        "name": hinted["name"],
        "design": hinted["design"],
        "fabric": hinted["fabric"],
        "category": hinted["category"],
        "latest_price": "144.0000",
    });
    let navy = intake_sku(&owner, supplier_id, "CUSH-NAV", navy).await;

    let payload = json!({
        "supplier_id": supplier_id,
        "document_number": "PF-2041",
        "document_date": "2026-03-01",
        "currency": "ZAR",
        "payment_terms": "50% deposit, balance before dispatch",
        "deposit": "50%",
        "vat_total": "303.90",
        "total": "2449.90",
        "charges": [{"description": "Shipping", "amount": "120.00"}],
        "lines": [
            {
                "supplier_code": "CUSH-RED",
                "description": "Red linen cushion 45cm",
                "qty": 10,
                "unit_price": "145.0000",
                "sku_id": red["sku"]["id"],
                "skip": false,
            },
            {
                "supplier_code": "CUSH-NAV",
                "description": "Navy linen cushion 45cm",
                "qty": 4,
                "unit_price": "144.0000",
                "sku_id": navy["sku"]["id"],
                "skip": false,
            },
        ],
    });
    let saved = confirm_proforma(&owner, &payload).await.expect(200);
    let order = &saved["purchase_order"];
    assert_eq!(order["status"], "open");
    assert!(order["proforma_id"].is_string(), "{order}");
    assert_eq!(order["proforma_id"], saved["proforma"]["id"]);
    assert_eq!(saved["proforma"]["invoice_number"], "PF-2041");
    assert_eq!(list(&order["lines"]).len(), 2);
    let stored = owner
        .get(&format!("{ORDERS}/{}", text(&order["id"])))
        .await
        .json();
    assert_eq!(stored["status"], "open");

    let prices = app.rows(
        "SELECT supplier_sku FROM sku_supplier_prices WHERE supplier_id = $1::uuid",
        &[supplier_id],
    );
    let codes: BTreeSet<&str> = prices
        .iter()
        .map(|price| text(&price["supplier_sku"]))
        .collect();
    assert_eq!(codes, BTreeSet::from(["CUSH-NAV", "CUSH-RED"]));

    let again = review(&app, &owner, &read_proforma()).await;
    assert!(flagged(&again, "duplicate_proforma"));
    let duplicate = confirm_proforma(&owner, &payload).await;
    assert_eq!(duplicate.status(), 409, "{}", duplicate.text());
}

/// Every supplier, proforma and purchase order, as listed.
async fn records(client: &Client) -> Vec<Value> {
    let mut lists = Vec::new();
    for path in ["/api/v1/suppliers", "/api/v1/proformas", ORDERS] {
        lists.push(client.get(path).await.expect(200));
    }
    lists
}

const WRONG_CURRENCY: &str = "Proforma currency EUR does not match supplier currency USD.";

#[actix_web::test]
async fn test_confirm_rejects_supplier_currency_mismatch() {
    for create_supplier in [false, true] {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let mut payload = json!({
            "document_number": "PF-EUR",
            "document_date": "2026-04-01",
            "currency": "EUR",
            "lines": [{"description": "Side table", "qty": 1, "unit_price": "500.00"}],
        });
        if create_supplier {
            payload["create_supplier"] =
                json!({"name": "New Import Supplier", "default_currency": "USD"});
        } else {
            let supplier = json!({"name": "Import Supplier", "default_currency": "USD"});
            let supplier = create_party(&owner, "suppliers", supplier).await;
            payload["supplier_id"] = supplier["id"].clone();
        }
        let before = records(&owner).await;

        let refused = confirm_proforma(&owner, &payload).await;

        assert_eq!(refused.status(), 400, "{}", refused.text());
        assert_eq!(refused.json()["detail"], WRONG_CURRENCY);
        assert_eq!(records(&owner).await, before, "new: {create_supplier}");
    }
}

#[actix_web::test]
async fn test_manual_order_rejects_mismatched_stored_proforma() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = json!({"name": "Manual imports", "default_currency": "USD"});
    let supplier = create_party(&owner, "suppliers", supplier).await;
    let form = [
        ("supplier_id", text(&supplier["id"])),
        ("invoice_number", "PF-EUR-STORED"),
        ("invoice_date", "2026-04-01"),
        ("currency", "EUR"),
    ];
    let proforma = file_proforma(&owner, &form).await.expect(201);
    let order = json!({
        "supplier_id": supplier["id"],
        "proforma_id": proforma["id"],
        "submit_for_approval": true,
        "lines": [loose_line("Side table", 1, "500")],
    });
    let refused = owner.post(ORDERS, order).await;
    assert_eq!(refused.status(), 400, "{}", refused.text());
    assert_eq!(refused.json()["detail"], WRONG_CURRENCY);
}

#[actix_web::test]
async fn test_confirm_can_create_a_new_supplier() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let item = sku("VEL-ONE").create(&owner).await;
    let payload = json!({
        "create_supplier": {
            "name": "New Mill Imports",
            "vat_number": "4111111111",
            "address": "1 Mill Street, Johannesburg",
            "default_currency": "ZAR",
        },
        "document_number": "PF-9",
        "document_date": "2026-04-01",
        "currency": "ZAR",
        "lines": [{
            "description": "Side table",
            "qty": 1,
            "unit_price": "500.00",
            "sku_id": item["id"],
        }],
    });
    confirm_proforma(&owner, &payload).await.expect(200);
    let suppliers = owner.get("/api/v1/suppliers").await.expect(200);
    let created = row(&suppliers, "name", "New Mill Imports");
    assert_eq!(created["vat_number"], "4111111111");
    assert_eq!(created["address"], "1 Mill Street, Johannesburg");
}

#[actix_web::test]
async fn test_object_content_is_refused_by_extract_and_hinted_suggestions() {
    use firstout_backend::application::ports::ModelAnswer;

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let contents = [
        read_proforma(),
        json!({"name": "Fixture cushion", "design": "Cushion", "fabric": "Linen"}),
    ];
    for (index, content) in contents.into_iter().enumerate() {
        app.fakes().documents.answer_with(Ok(ModelAnswer::Body(
            json!({"choices": [{"message": {"content": content}}]}),
        )));
        let refused = if index == 0 {
            extract(&owner, "scan.pdf", "application/pdf", b"%PDF-1.4").await
        } else {
            owner
                .post(
                    "/api/v1/document-intake/sku-suggestions",
                    json!({
                        "description": "Fixture cushion", "hint": "Use linen"
                    }),
                )
                .await
        };
        assert_eq!(refused.status(), 400, "{}", refused.text());
        assert_eq!(
            refused.detail(),
            "Could not read this document. Try a clearer photo or a PDF with a text layer."
        );
    }
    assert_eq!(app.fakes().documents.requests().len(), 2);
    assert!(app.fakes().storage.calls().is_empty());
    for table in ["proformas", "purchase_orders", "skus"] {
        assert!(
            app.rows(&format!("SELECT id FROM {table}"), &[]).is_empty(),
            "{table}"
        );
    }
}

#[actix_web::test]
async fn test_empty_object_model_content_keeps_python_empty_result() {
    use firstout_backend::application::ports::ModelAnswer;
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let queue_empty = || {
        app.fakes().documents.answer_with(Ok(ModelAnswer::Body(
            json!({"choices": [{"message": {"content": {}}}]}),
        )));
    };
    queue_empty();
    let review = extract(&owner, "fixture.pdf", "application/pdf", b"%PDF-1.4")
        .await
        .expect(200);
    assert_eq!(review["document_number"], "");
    assert_eq!(review["lines"], json!([]));
    queue_empty();
    let suggested = owner
        .post(
            "/api/v1/document-intake/sku-suggestions",
            json!({
                "description": "Fixture cushion", "hint": "Keep defaults"
            }),
        )
        .await
        .expect(200);
    assert_eq!(suggested["source"], "model");
    assert_eq!(suggested["name"], "Fixture cushion");
}

#[actix_web::test]
async fn test_purchasing_forms_bind_the_last_raw_part_and_validate_in_signature_order() {
    use crate::support::factories::purchasing::MINIMAL_PDF;
    use actix_web::http::Method;

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let confirm = "/api/v1/document-intake/proformas/confirm";
    let missing = owner
        .request(Method::POST, confirm)
        .multipart(&[], &[])
        .send()
        .await;
    let missing = missing.expect(422);
    assert_eq!(missing["detail"][0]["loc"], json!(["body", "file"]));
    assert_eq!(missing["detail"][1]["loc"], json!(["body", "payload"]));

    let supplier = create_party(
        &owner,
        "suppliers",
        json!({"name": "Multipart binding supplier", "default_currency": "ZAR"}),
    )
    .await;
    let payload = json!({"supplier_id": supplier["id"], "document_number": "BOUND-FORM",
        "document_date": "2026-01-03", "currency": "ZAR",
        "lines": [{"description": "Fixture cushion", "unit_price": "12.00", "qty": 2}]})
    .to_string();
    let file = ("file", "invoice.pdf", "application/pdf", MINIMAL_PDF);
    let response = owner
        .request(Method::POST, confirm)
        .multipart(
            &[("payload", &payload)],
            &[
                file,
                ("payload", "wrong.pdf", "application/pdf", MINIMAL_PDF),
            ],
        )
        .send()
        .await
        .expect(422);
    assert_eq!(response["detail"][0]["loc"], json!(["body", "payload"]));
    assert_eq!(response["detail"][0]["type"], "string_type");
    let file_input = |name| {
        json!({
            "filename": "wrong.pdf", "size": MINIMAL_PDF.len(), "_max_mem_size": 1048576,
            "file": {"_file": {}, "_max_size": 1048576, "_rolled": false, "_TemporaryFileArgs": {
                "mode": "w+b", "buffering": -1, "suffix": null, "prefix": null,
                "encoding": null, "newline": null, "dir": null, "errors": null
            }},
            "headers": {"content-type": "application/pdf", "content-disposition":
                format!("form-data; name=\"{name}\"; filename=\"wrong.pdf\"")}
        })
    };
    assert_eq!(response["detail"][0]["input"], file_input("payload"));

    let response = owner
        .request(Method::POST, "/api/v1/proformas")
        .multipart(
            &[
                ("supplier_id", text(&supplier["id"])),
                ("invoice_number", "BOUND-MANUAL"),
                ("invoice_date", "2026-01-03"),
            ],
            &[
                file,
                ("currency", "wrong.pdf", "application/pdf", MINIMAL_PDF),
            ],
        )
        .send()
        .await
        .expect(422);
    assert_eq!(response["detail"][0]["loc"], json!(["body", "currency"]));
    assert_eq!(response["detail"][0]["type"], "string_type");
    assert_eq!(response["detail"][0]["input"], file_input("currency"));
    assert!(app.fakes().storage.calls().is_empty());
    assert!(app.rows("SELECT id FROM proformas", &[]).is_empty());
    assert!(app.rows("SELECT id FROM purchase_orders", &[]).is_empty());

    let id = uuid::Uuid::new_v4();
    let land = owner
        .request(Method::POST, &format!("/api/v1/purchase-orders/{id}/land"))
        .multipart(&[], &[])
        .send()
        .await
        .expect(422);
    let names: Vec<_> = list(&land["detail"])
        .iter()
        .map(|issue| text(&issue["loc"][1]))
        .collect();
    assert_eq!(
        names,
        [
            "fx_to_zar",
            "factory_invoice_number",
            "factory_amount",
            "factory_file",
            "freight_invoice_number",
            "freight_amount",
            "freight_currency",
            "freight_file",
            "clearance_invoice_number",
            "clearance_amount",
            "clearance_currency",
            "clearance_file"
        ]
    );

    let proforma = owner
        .request(Method::POST, "/api/v1/proformas")
        .multipart(
            &[("invoice_number", "MULTIPART-TYPES")],
            &[
                file,
                ("supplier_id", "wrong.pdf", "application/pdf", MINIMAL_PDF),
                ("invoice_date", "wrong.pdf", "application/pdf", MINIMAL_PDF),
            ],
        )
        .send()
        .await
        .expect(422);
    for (index, (name, kind)) in [("supplier_id", "uuid_type"), ("invoice_date", "date_type")]
        .into_iter()
        .enumerate()
    {
        let issue = &proforma["detail"][index];
        assert_eq!(issue["loc"], json!(["body", name]));
        assert_eq!(issue["type"], kind);
        assert_eq!(issue["input"], file_input(name));
    }

    let land = owner
        .request(Method::POST, &format!("/api/v1/purchase-orders/{id}/land"))
        .multipart(
            &[
                ("fx_to_zar", "1"),
                ("factory_invoice_number", "FACT"),
                ("factory_amount", "12"),
            ],
            &[
                (
                    "factory_currency",
                    "wrong.pdf",
                    "application/pdf",
                    MINIMAL_PDF,
                ),
                (
                    "factory_amount",
                    "wrong.pdf",
                    "application/pdf",
                    MINIMAL_PDF,
                ),
            ],
        )
        .send()
        .await
        .expect(422);
    for (index, (name, kind)) in [
        ("factory_amount", "decimal_type"),
        ("factory_currency", "string_type"),
    ]
    .into_iter()
    .enumerate()
    {
        let issue = &land["detail"][index];
        assert_eq!(issue["loc"], json!(["body", name]));
        assert_eq!(issue["type"], kind);
        assert_eq!(issue["input"], file_input(name));
    }
    assert_eq!(land["detail"][2]["loc"], json!(["body", "factory_file"]));
}

#[actix_web::test]
async fn test_slow_intake_provider_leaves_the_only_db_connection_available() {
    use firstout_backend::{
        app::InProcess,
        application::ports::{DocumentModel, ModelAnswer},
        domain::error::Result,
        infrastructure::db::Db,
        state::AppState,
    };
    use std::{
        sync::{Arc, Mutex, mpsc},
        time::Duration,
    };

    struct WaitingModel {
        started: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
        resume: Mutex<mpsc::Receiver<()>>,
    }
    impl DocumentModel for WaitingModel {
        fn complete(&self, _: &Value, _: Duration) -> Result<ModelAnswer> {
            self.started
                .lock()
                .unwrap()
                .take()
                .unwrap()
                .send(())
                .unwrap();
            self.resume
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(8))
                .unwrap();
            Ok(ModelAnswer::Body(
                json!({"choices": [{"message": {"content": read_proforma().to_string()}}]}),
            ))
        }
    }

    let app = TestApp::new().await;
    let (release, resume) = mpsc::channel();
    let (started, ready) = tokio::sync::oneshot::channel();
    let mut ports = app.state().ports().clone();
    ports.documents = Arc::new(WaitingModel {
        started: Mutex::new(Some(started)),
        resume: Mutex::new(resume),
    });
    let state = AppState::new(
        app.state().config().clone(),
        ports,
        Db::new(&app.app_url(), 1, None),
    );
    let client =
        Client::new(InProcess::new(state).await).acting_as(app.mcp_actor("owner@example.com"));
    let reading = actix_web::rt::spawn({
        let owner = client.clone();
        async move { extract(&owner, "fixture.pdf", "application/pdf", b"%PDF-1.4").await }
    });
    actix_web::rt::time::timeout(Duration::from_secs(4), ready)
        .await
        .unwrap()
        .unwrap();
    let unrelated =
        actix_web::rt::time::timeout(Duration::from_secs(2), client.get("/api/v1/proformas")).await;
    release.send(()).unwrap();
    reading.await.unwrap().expect(200);
    unrelated
        .expect("the document request kept the only database connection")
        .expect(200);
}

#[actix_web::test]
async fn test_model_refusals_and_text_parts_use_legacy_messages() {
    use firstout_backend::{application::ports::ModelAnswer, domain::error::Error};

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let hint = || json!({"description": "Fixture cushion", "hint": "Use linen"});
    let route = "/api/v1/document-intake/sku-suggestions";
    let scan = || extract(&owner, "fixture.pdf", "application/pdf", b"%PDF-1.4");
    let not_configured = scan().await.expect(503);
    assert_eq!(
        not_configured,
        json!({"detail":{"code":"document_llm_unconfigured"}})
    );
    app.fakes()
        .documents
        .answer_with(Ok(ModelAnswer::Refused(429)));
    assert_eq!(
        scan().await.expect(400)["detail"],
        "The document reader failed. Try again or type the document in by hand."
    );
    app.fakes()
        .documents
        .answer_with(Ok(ModelAnswer::Refused(429)));
    assert_eq!(
        owner.post(route, hint()).await.expect(400)["detail"],
        "Could not apply that hint. You can still fill the SKU in yourself."
    );
    app.fakes().documents.answer_with(Err(Error::validation(
        "The document reader could not be reached. Try again.",
    )));
    assert_eq!(
        scan().await.expect(400)["detail"],
        "The document reader could not be reached. Try again."
    );
    app.fakes()
        .documents
        .answer_with(Ok(ModelAnswer::Body(json!({"choices": []}))));
    assert_eq!(
        scan().await.expect(400)["detail"],
        "The document reader returned an empty response."
    );
    app.fakes().documents.answer("invalid");
    assert_eq!(
        scan().await.expect(400)["detail"],
        "Could not read this document. Try a clearer photo or a PDF with a text layer."
    );

    let valid = read_proforma().to_string();
    let (first, last) = valid.split_at(valid.find("document_number").unwrap());
    app.fakes().documents.answer_with(Ok(ModelAnswer::Body(json!({"choices":[{"message":{
        "content":[{"type":"text","text":format!("\x60\x60\x60json\n{first}")}, {"ignored":true},
                   {"type":"text","text":format!("{last}\n\x60\x60\x60")}]
    }}]}))));
    let review = scan().await.expect(200);
    assert_eq!(review["document_number"], "PF-2041");
    assert!(app.rows("SELECT id FROM proformas", &[]).is_empty());
    assert!(app.rows("SELECT id FROM skus", &[]).is_empty());
}

#[actix_web::test]
async fn test_proforma_filing_and_archiving_stay_committed_when_refresh_fails() {
    use crate::support::factories::purchase_orders::hide_after_commit;
    for archive in [false, true] {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let supplier = create_party(
            &owner,
            "suppliers",
            json!({"name": "Proforma response supplier"}),
        )
        .await;
        let form = [
            ("supplier_id", text(&supplier["id"])),
            ("invoice_number", "RELOAD-PF"),
            ("invoice_date", "2026-01-03"),
        ];
        let response = if archive {
            let filed = file_proforma(&owner, &form).await.expect(201);
            hide_after_commit(&app, "proformas", "proformas", "id", "NEW.is_archived");
            let path = format!("/api/v1/proformas/{}/archive", text(&filed["id"]));
            owner.patch(&path, json!({"is_archived": true})).await
        } else {
            hide_after_commit(
                &app,
                "proformas",
                "proformas",
                "id",
                "NEW.invoice_number = 'RELOAD-PF'",
            );
            file_proforma(&owner, &form).await
        };
        assert_eq!(
            response.status(),
            500,
            "archive={archive}: {}",
            response.text()
        );
        let forms = app.rows(
            "SELECT invoice_number, is_archived, currency, pdf_storage_key FROM proformas",
            &[],
        );
        assert_eq!(forms.len(), 1);
        assert_eq!(forms[0]["invoice_number"], "RELOAD-PF");
        assert_eq!(forms[0]["currency"], "USD");
        assert_eq!(forms[0]["is_archived"], archive);
        assert!(forms[0]["pdf_storage_key"].is_string());
        assert_eq!(
            app.fakes()
                .storage
                .calls()
                .iter()
                .filter(|c| c.starts_with("save "))
                .count(),
            1
        );
    }
}

#[actix_web::test]
async fn test_confirm_stays_committed_when_the_snapshot_response_cannot_reload() {
    use crate::support::factories::purchase_orders::hide_after_commit;
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_party(
        &owner,
        "suppliers",
        json!({"name": "Confirm response supplier", "default_currency": "ZAR"}),
    )
    .await;
    let item = sku("INTAKE-RELOAD").create(&owner).await;
    hide_after_commit(
        &app,
        "purchase_orders",
        "purchase_orders",
        "id",
        "NEW.intake_snapshot IS NOT NULL",
    );
    let payload = json!({"supplier_id": supplier["id"], "document_number": "RELOAD-CONFIRM",
        "document_date": "2026-01-03", "currency": "ZAR",
        "lines": [{"sku_id": item["id"], "supplier_code": "INBOUND-ONLY", "description": "Fixture cushion",
                   "unit_price": "12.00", "qty": 2}]});
    let response = confirm_proforma(&owner, &payload).await;
    assert_eq!(response.status(), 404, "{}", response.text());
    assert_eq!(response.detail(), "Purchase order not found");
    let forms = app.rows("SELECT id, invoice_number FROM proformas", &[]);
    let orders = app.rows(
        "SELECT proforma_id, status, intake_snapshot FROM purchase_orders",
        &[],
    );
    assert_eq!(forms.len(), 1);
    assert_eq!(orders.len(), 1);
    assert_eq!(orders[0]["proforma_id"], forms[0]["id"]);
    assert_eq!(orders[0]["status"], "open");
    assert_eq!(
        orders[0]["intake_snapshot"]["lines"][0]["sku_id"],
        item["id"]
    );
    let prices = app.rows(
        "SELECT supplier_sku, latest_price::text AS amount FROM sku_supplier_prices",
        &[],
    );
    assert_eq!(
        prices,
        [json!({"supplier_sku": "INBOUND-ONLY", "amount": "12.0000"})]
    );
}

#[actix_web::test]
async fn test_guided_sku_preserves_each_write_before_a_failed_reload() {
    use crate::support::factories::purchase_orders::hide_after_commit;
    for phase in ["create", "assign", "price"] {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let supplier = create_party(
            &owner,
            "suppliers",
            json!({"name": "Guided response supplier"}),
        )
        .await;
        match phase {
            "create" => {
                hide_after_commit(&app, "skus", "skus", "id", "NEW.our_ref = 'RELOAD-GUIDED'")
            }
            "assign" => hide_after_commit(
                &app,
                "skus",
                "skus",
                "id",
                "NEW.preferred_supplier_id IS NOT NULL",
            ),
            _ => hide_after_commit(&app, "skus", "sku_supplier_prices", "sku_id", "true"),
        }
        let response = owner
            .post(
                "/api/v1/document-intake/skus",
                json!({
                    "supplier_id": supplier["id"], "supplier_sku": "RELOAD-GUIDED-SUP",
                    "our_ref": "RELOAD-GUIDED", "our_barcode": "RELOAD-GUIDED-BC",
                    "name": "Guided fixture", "design": "Guided fixture", "fabric": "Linen",
                    "latest_price": "12.00"
                }),
            )
            .await;
        let expected = if phase == "price" { 404 } else { 500 };
        assert_eq!(response.status(), expected, "{phase}: {}", response.text());
        let skus = app.rows(
            "SELECT id, preferred_supplier_id FROM skus WHERE our_ref = 'RELOAD-GUIDED'",
            &[],
        );
        assert_eq!(skus.len(), 1);
        let preference = if phase == "create" {
            Value::Null
        } else {
            supplier["id"].clone()
        };
        assert_eq!(skus[0]["preferred_supplier_id"], preference, "{phase}");
        let prices = app.rows(
            "SELECT supplier_id, supplier_sku FROM sku_supplier_prices WHERE sku_id = $1::uuid",
            &[text(&skus[0]["id"])],
        );
        if phase == "price" {
            assert_eq!(
                prices,
                [json!({"supplier_id": supplier["id"], "supplier_sku": "RELOAD-GUIDED-SUP"})]
            );
        } else {
            assert!(prices.is_empty(), "{phase}");
        }
    }
}

#[actix_web::test]
async fn test_pdf_text_and_file_parts_match_the_reference_for_varied_pages() {
    use base64::{Engine, engine::general_purpose::STANDARD};

    let first = "Synthetic supplier quote fixture: page one shows ITEM-ONE and a quantity of twelve pieces.";
    let second =
        "Second synthetic page shows ITEM-TWO and says collection is local to the fixture.";
    let text = format!("--- page 1 ---\n{first}\n\n--- page 2 ---\n{second}");
    for (name, data, expected, raw) in [
        (
            "multipage.pdf",
            &include_bytes!("fixtures/intake/multipage.pdf")[..],
            text.as_str(),
            false,
        ),
        (
            "partly-scanned.pdf",
            &include_bytes!("fixtures/intake/partly-scanned.pdf")[..],
            "--- page 2 ---\nITEM-ONLY",
            true,
        ),
        (
            "image-only.pdf",
            &include_bytes!("fixtures/intake/image-only.pdf")[..],
            "",
            true,
        ),
        (
            "empty-password.pdf",
            &include_bytes!("fixtures/intake/empty-password.pdf")[..],
            text.as_str(),
            false,
        ),
        (
            "",
            &include_bytes!("fixtures/intake/image-only.pdf")[..],
            "",
            true,
        ),
    ] {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        model_answers(&app, &read_proforma());
        extract(&owner, name, "application/pdf", data)
            .await
            .expect(200);
        let mut wanted = Vec::new();
        if !expected.is_empty() {
            wanted.push(("text".into(), json!({"type":"text", "text":expected})));
        }
        if raw {
            let filename = if name.is_empty() {
                "document.pdf"
            } else {
                name
            };
            let encoded = format!("data:application/pdf;base64,{}", STANDARD.encode(data));
            wanted.push((
                "file".into(),
                json!({"type":"file", "file":{"filename":filename, "file_data":encoded}}),
            ));
        }
        assert!(
            document_parts(&app) == wanted,
            "{name}: wrong outbound document parts"
        );
    }
}

#[actix_web::test]
async fn test_pdf_upload_limits_refuse_before_calling_the_provider() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let empty = extract(&owner, "empty.pdf", "application/pdf", &[])
        .await
        .expect(400);
    assert_eq!(empty["detail"], "Choose a PDF, JPG, or PNG.");
    let size = firstout_backend::domain::bills::MAX_UPLOAD_BYTES;
    let oversized = vec![b'x'; size + 1];
    let oversized = extract(&owner, "large.pdf", "application/pdf", &oversized)
        .await
        .expect(400);
    assert_eq!(oversized["detail"], "That file is larger than 8 MB.");
    assert!(app.fakes().documents.requests().is_empty());
    assert!(app.fakes().storage.calls().is_empty());
}

#[actix_web::test]
async fn test_intake_and_purchasing_downloads_over_loopback() {
    use actix_web::HttpServer;
    use firstout_backend::app::create;
    use std::{net::TcpListener, time::Duration};

    const PDF: &[u8] = include_bytes!("fixtures/sample_proforma.pdf");
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x02\x00\x00\x00\x90wS\xde\x00\x00\x00\x0cIDATx\x9cc\x00\x01\x00\x00\x05\x00\x01\r\n-\xb4\x00\x00\x00\x00IEND\xaeB\x60\x82";

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_party(
        &owner,
        "suppliers",
        json!({"name": "Loopback intake supplier", "default_currency": "ZAR"}),
    )
    .await;
    let item = sku("INTAKE-LOOPBACK").create(&owner).await;
    let owner_token = app.token_for("owner@example.com").sign();
    let warehouse_token = app.token_for("warehouse@example.com").sign();
    let state = app.state().clone();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/api/v1", listener.local_addr().unwrap());
    let server = HttpServer::new(move || create(state.clone()))
        .workers(1)
        .disable_signals()
        .listen(listener)
        .unwrap()
        .run();
    let handle = server.handle();
    let task = actix_web::rt::spawn(server);
    let http = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(8))
        .build()
        .unwrap();

    let upload = |route: &str, fields: &[(&str, &str)], file: (&str, &str, &[u8])| {
        let (filename, mime, bytes) = file;
        let mut body = Vec::new();
        for (name, value) in fields {
            body.extend(format!("--fixture\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").bytes());
        }
        body.extend(format!("--fixture\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\nContent-Type: {mime}\r\n\r\n").bytes());
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n--fixture--\r\n");
        http.post(format!("{url}{route}"))
            .header("host", "test")
            .header("content-type", "multipart/form-data; boundary=fixture")
            .body(body)
    };
    let reading = || {
        upload(
            "/document-intake/proformas/extract",
            &[],
            ("fixture.pdf", "application/pdf", PDF),
        )
    };
    assert_eq!(reading().send().await.unwrap().status(), 401);
    assert_eq!(
        reading()
            .bearer_auth(&warehouse_token)
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    assert!(app.fakes().documents.requests().is_empty());
    model_answers(&app, &read_proforma());
    let reply = reading().bearer_auth(&owner_token).send().await.unwrap();
    assert_eq!(reply.status(), 200);
    let read: Value = reply.json().await.unwrap();
    assert_eq!(read["document_number"], "PF-2041");
    assert_eq!(document_parts(&app)[0].0, "text");

    let payload = json!({"supplier_id": supplier["id"], "document_number": "LOOPBACK-IMAGE",
        "document_date": "2026-03-01", "currency": "ZAR",
        "lines": [{"sku_id": item["id"], "supplier_code": "LOOP-SKU", "description": "Fixture item",
                   "qty": 2, "unit_price": "10.00"}]})
    .to_string();
    let confirm = || {
        upload(
            "/document-intake/proformas/confirm",
            &[("payload", &payload)],
            ("fixture.png", "image/png", PNG),
        )
        .bearer_auth(&owner_token)
    };
    let filed = confirm().send().await.unwrap();
    let status = filed.status();
    let body = filed.text().await.unwrap();
    assert_eq!(status, 200, "{body}");
    let recorded: Value = serde_json::from_str(&body).unwrap();
    let form = text(&recorded["proforma"]["id"]);
    let order = text(&recorded["purchase_order"]["id"]);
    assert_eq!(recorded["purchase_order"]["proforma_id"], form);
    assert_eq!(confirm().send().await.unwrap().status(), 409);

    let manual = upload(
        "/proformas",
        &[
            ("supplier_id", text(&supplier["id"])),
            ("invoice_number", "LOOPBACK-MANUAL"),
            ("invoice_date", "2026-03-01"),
        ],
        ("fixture.pdf", "application/pdf", PDF),
    )
    .bearer_auth(&owner_token)
    .send()
    .await
    .unwrap();
    assert_eq!(manual.status(), 201);
    assert_eq!(manual.json::<Value>().await.unwrap()["currency"], "USD");

    for (route, mime, attachment) in [
        (format!("/proformas/{form}/file"), "image/png", true),
        (
            format!("/purchase-orders/{order}/pdf"),
            "application/pdf",
            true,
        ),
        (
            format!("/purchase-orders/{order}/packing-sheet"),
            "application/pdf",
            false,
        ),
    ] {
        let get = || http.get(format!("{url}{route}")).header("host", "test");
        assert_eq!(get().send().await.unwrap().status(), 401);
        let downloaded = get().bearer_auth(&owner_token).send().await.unwrap();
        assert_eq!(downloaded.status(), 200, "{route}");
        assert_eq!(downloaded.headers()["content-type"], mime);
        let disposition = downloaded.headers().get("content-disposition");
        assert_eq!(disposition.is_some(), attachment, "{route}");
        if let Some(disposition) = disposition {
            assert!(
                disposition
                    .to_str()
                    .unwrap()
                    .starts_with("attachment; filename=")
            );
        }
        let bytes = downloaded.bytes().await.unwrap();
        if mime == "image/png" {
            assert_eq!(bytes.as_ref(), PNG);
        } else {
            assert!(bytes.starts_with(b"%PDF-"));
        }
    }
    assert_eq!(app.rows("SELECT id FROM proformas", &[]).len(), 2);
    assert_eq!(app.rows("SELECT id FROM purchase_orders", &[]).len(), 1);
    assert_eq!(
        app.rows("SELECT supplier_sku FROM sku_supplier_prices", &[]),
        [json!({"supplier_sku":"LOOP-SKU"})]
    );
    handle.stop(true).await;
    task.await.unwrap().unwrap();
}

#[actix_web::test]
async fn test_purchasing_intake_never_opens_storage_for_another_tenant() {
    use crate::support::factories::rows::business_with_owner;

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (_, foreign) = business_with_owner(&app, "foreign-intake-fixture");
    let supplier_body = |name| json!({"name": name, "default_currency": "ZAR"});
    let local_supplier = create_party(&owner, "suppliers", supplier_body("Local fixture")).await;
    let supplier = create_party(&foreign, "suppliers", supplier_body("Foreign fixture")).await;
    let item = sku("FOREIGN-INTAKE-SKU").create(&foreign).await;
    let filed = file_proforma(
        &foreign,
        &[
            ("supplier_id", text(&supplier["id"])),
            ("invoice_number", "FOREIGN-SYNTHETIC"),
            ("invoice_date", "2026-03-01"),
            ("currency", "ZAR"),
        ],
    )
    .await
    .expect(201);
    let path = format!("/api/v1/proformas/{}", text(&filed["id"]));
    let before = app.fakes().storage.calls();
    for path in [path.clone(), format!("{path}/file")] {
        let response = owner.get(&path).await;
        assert_eq!(response.status(), 404, "{path}: {}", response.text());
        assert_eq!(response.detail(), "Proforma not found");
    }

    for (supplier_id, sku_id, detail) in [
        (supplier["id"].clone(), Value::Null, "Supplier not found"),
        (
            local_supplier["id"].clone(),
            item["id"].clone(),
            "SKU not found",
        ),
    ] {
        let payload = json!({"supplier_id": supplier_id, "document_number": "CROSS-TENANT-FIXTURE",
        "document_date": "2026-03-01", "currency": "ZAR", "lines": [
            {"sku_id":sku_id, "description": "Fixture item", "qty": 2, "unit_price": "10.00"}
        ]});
        let response = confirm_proforma(&owner, &payload).await;
        assert_eq!(response.status(), 404, "{}", response.text());
        assert_eq!(response.detail(), detail);
    }
    assert_eq!(app.fakes().storage.calls(), before);
    assert_eq!(app.rows("SELECT id FROM proformas", &[]).len(), 1);
    assert!(app.rows("SELECT id FROM purchase_orders", &[]).is_empty());
}

#[actix_web::test]
async fn test_confirm_does_not_file_when_a_committed_new_supplier_cannot_reload() {
    use crate::support::factories::purchase_orders::hide_after_commit;
    let app = TestApp::new().await;
    let owner = app.owner().await;
    hide_after_commit(
        &app,
        "suppliers",
        "suppliers",
        "id",
        "NEW.name = 'Committed fixture supplier'",
    );
    let payload = json!({"create_supplier":{"name": "Committed fixture supplier", "default_currency": "ZAR"},
        "document_number": "SUPPLIER-RELOAD", "document_date": "2026-03-01", "currency": "ZAR",
        "lines": [{"description": "Fixture item", "qty": 2, "unit_price": "10.00"}]});
    let response = confirm_proforma(&owner, &payload).await;
    assert_eq!(response.status(), 500, "{}", response.text());
    assert_eq!(
        app.rows("SELECT name FROM suppliers", &[]),
        [json!({"name":"Committed fixture supplier"})]
    );
    assert!(app.fakes().storage.calls().is_empty());
    assert!(app.rows("SELECT id FROM proformas", &[]).is_empty());
    assert!(app.rows("SELECT id FROM purchase_orders", &[]).is_empty());
}
