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
        json!({"name": "Multipart binding supplier"}),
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
    assert_eq!(response["detail"][0]["input"]["filename"], "wrong.pdf");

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
    assert_eq!(response["detail"][0]["input"]["filename"], "wrong.pdf");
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
}
