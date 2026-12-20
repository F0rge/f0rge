//! Requests as Pydantic reads them, over HTTP. No Python test covers these; every answer here
//! was also asked of the Python app through the bridge. The long list of single values is
//! `fixtures/pydantic_golden.json`.

use actix_web::http::Method;
use serde_json::{Value, json};

use crate::support::{
    Client, Response, TestApp,
    factories::{
        customers::create_customer,
        document_intake::{confirm_proforma, model_answers, read_proforma, review},
        invoices::create_invoice,
        ledger::{account_ids, id_of, list},
        parties::create_party,
        purchase_orders::{loose_line, order_path, raise_order},
        purchasing::create_supplier,
        skus::{sku, sku_path},
    },
};

const INVOICES: &str = "/api/v1/invoices";
const NOBODY: &str = "00000000-0000-4000-8000-000000000001";

/// The type, place and text of the only fault.
fn only_fault(response: &Response, told: &str) -> (Value, Value, String) {
    let body = response.expect(422);
    let faults = list(&body["detail"]);
    assert_eq!(faults.len(), 1, "{told}: {body}");
    let message = faults[0]["msg"].as_str().unwrap().to_owned();
    (faults[0]["type"].clone(), faults[0]["loc"].clone(), message)
}

#[actix_web::test]
async fn a_malformed_time_is_refused_and_every_accepted_form_is_read() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let path = sku_path(&sku("TIMES").create(&owner).await);
    let ask = async |at: &str| {
        let body = json!({"made_to_order_expires_at": at});
        owner.patch(&path, body).await
    };
    let extra = "unexpected extra characters at the end of the input";
    for (at, reason) in [
        ("2026-09-28T18:00:00+02:99", extra),
        ("2026-09-28T18:00:00+01:60", extra),
        ("2026-09-28T18:00:00+02", extra),
        ("2026-09-28T18:00:00+02:00trailing", extra),
        ("2026-09-28T18:00:00 +02:00", extra),
        ("2026-09-28T18:00:60Z", extra),
        ("2026-09-28T8:00:00Z", extra),
        ("2026-09-28T24:00:00Z", extra),
        (" 2026-09-28T18:00:00Z", "invalid character in year"),
        (
            "2026-02-30T18:00:00Z",
            "day value is outside expected range",
        ),
        ("tomorrow", "input is too short"),
    ] {
        let (kind, place, message) = only_fault(&ask(at).await, at);
        assert_eq!(kind, "datetime_from_date_parsing", "{at}");
        assert_eq!(place, json!(["body", "made_to_order_expires_at"]));
        let told = format!("Input should be a valid datetime or date, {reason}");
        assert_eq!(message, told, "{at}");
    }
    // Read, and refused only because an offer needs its other fields too.
    for at in [
        "2026-09-28T18:00:00+02:00",
        "2026-09-28T18:00:00-0230",
        "2026-09-28T18:00:00\u{2212}02:00",
        "2026-09-28T18:00:00,5Z",
        "2026-09-28 18:00",
        "2026-09-28",
        "1790000000",
        "1790000000.5",
    ] {
        let answer = ask(at).await.expect(400);
        let told = answer["detail"].as_str().unwrap();
        assert!(told.contains("must be set together"), "{at}: {answer}");
    }
}

#[actix_web::test]
async fn a_malformed_id_is_told_in_pydantics_words() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    for (id, reason) in [
        ("x", "invalid character: found `x` at 1"),
        (
            "12",
            "invalid length: expected length 32 for simple format, found 2",
        ),
        (
            "123456781234123412341234567890123",
            "invalid length: expected length 32 for simple format, found 33",
        ),
        (
            "12345678-1234-1234-1234-12345678901",
            "invalid group length in group 4: expected 12, found 11",
        ),
        (
            "1234567-1234-1234-1234-123456789012",
            "invalid group length in group 0: expected 8, found 7",
        ),
        (
            "12345678-1234-1234-123456789012",
            "invalid group count: expected 5, found 4",
        ),
        (
            "12345678-1234-1234-1234-12345678901g",
            "invalid character: found `g` at 36",
        ),
        (
            "{12345678123412341234123456789012}",
            "invalid group count: expected 5, found 1",
        ),
        (
            "URN:UUID:12345678-1234-1234-1234-123456789012",
            "invalid character: found `U` at 1",
        ),
    ] {
        let in_path = format!("/api/v1/skus/{}", id.replace(['{', '}'], ""));
        let in_query = owner.request(Method::GET, "/api/v1/skus");
        let in_query = in_query.query(&[("preferred_supplier_id", id)]).send();
        let body = json!({"customer_id": id, "issue_date": "2026-07-01", "lines": [line(1)]});
        let mut answers = vec![
            (in_query.await, json!(["query", "preferred_supplier_id"])),
            (
                owner.post(INVOICES, body).await,
                json!(["body", "customer_id"]),
            ),
        ];
        if !id.starts_with('{') {
            answers.push((owner.get(&in_path).await, json!(["path", "sku_id"])));
        }
        for (answer, expected_place) in answers {
            let (kind, place, message) = only_fault(&answer, id);
            assert_eq!((kind, place), (json!("uuid_parsing"), expected_place));
            let told = format!("Input should be a valid UUID, {reason}");
            assert_eq!(message, told, "{id}");
        }
    }
    for id in [
        NOBODY.to_owned(),
        NOBODY.replace('-', ""),
        format!("{{{NOBODY}}}"),
        format!("urn:uuid:{NOBODY}"),
    ] {
        let found = owner.request(Method::GET, "/api/v1/skus");
        let found = found.query(&[("preferred_supplier_id", &id)]).send().await;
        assert_eq!(list(&found.expect(200)).len(), 0, "{id}");
    }
}

fn line(qty: impl Into<Value>) -> Value {
    json!({"description": "Delivery", "qty": qty.into(), "unit_ex_vat": "10.00"})
}

async fn preview(client: &Client, customer_id: &str, qty: impl Into<Value>) -> Response {
    let body = json!({"customer_id": customer_id, "lines": [line(qty)]});
    client.post(&format!("{INVOICES}/preview"), body).await
}

#[actix_web::test]
async fn whole_numbers_are_read_as_pydantic_reads_them() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = create_customer(&owner, "Numbers").await;
    for refused in ["_1", "1_", "1__0", "1e1", "1.5", "+-1", "0x1", ""] {
        let asked = owner.request(Method::GET, "/api/v1/skus");
        let in_query = asked.query(&[("limit", refused)]).send().await;
        for (answer, expected_place) in [
            (in_query, json!(["query", "limit"])),
            (
                preview(&owner, &customer, refused).await,
                json!(["body", "lines", 0, "qty"]),
            ),
        ] {
            let (kind, place, _) = only_fault(&answer, refused);
            assert_eq!((kind, place), (json!("int_parsing"), expected_place));
        }
    }
    for (qty, read) in [
        (json!("1_0"), 10),
        (json!(" +07 "), 7),
        (json!("2.0"), 2),
        (json!(3.0), 3),
        (json!(true), 1),
    ] {
        let priced = preview(&owner, &customer, qty.clone()).await.expect(200);
        assert_eq!(priced["lines"][0]["qty"], read, "{qty}");
    }
    // Past the Rust type, the field's own bound still answers.
    for limit in ["5000000000", "99999999999999999999"] {
        let asked = owner.request(Method::GET, "/api/v1/skus");
        let (kind, _, message) = only_fault(&asked.query(&[("limit", limit)]).send().await, limit);
        assert_eq!(kind, "less_than_equal");
        assert_eq!(message, "Input should be less than or equal to 100");
    }
    let terms = json!({"payment_terms_days": 5_000_000_000_i64});
    let (kind, _, message) = only_fault(&owner.patch("/api/v1/settings", terms).await, "terms");
    assert_eq!(kind, "less_than_equal");
    assert_eq!(message, "Input should be less than or equal to 365");
}

#[actix_web::test]
async fn a_quantity_above_32_bits_goes_as_far_as_in_python() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = create_customer(&owner, "Wholesaler").await;
    let supplier = create_supplier(&owner, "Screws").await;
    let many = 3_000_000_000_i64;

    let priced = preview(&owner, &customer, many).await.expect(200);
    assert_eq!(priced["lines"][0]["qty"], many);
    assert_eq!(priced["subtotal_ex_vat"], "30000000000.00");
    let unknown = preview(&owner, NOBODY, many).await;
    assert_eq!(unknown.expect(404)["detail"], "Customer not found");

    let bill = json!({
        "supplier_id": supplier, "supplier_ref": "SCREWS-1", "issue_date": "2026-07-01", "currency": "ZAR",
        "lines": [{"description": "Screws", "qty": many, "unit_amount": "0.10"}],
    });
    let bill = owner.post("/api/v1/bills", bill).await.expect(201);
    assert_eq!(bill["lines"][0]["qty"].as_f64(), Some(3e9));

    // An invoice line keeps its quantity in a 32-bit column: both apps fail when they write it.
    let body = json!({"customer_id": customer, "issue_date": "2026-07-01", "lines": [line(many)]});
    assert_eq!(owner.post(INVOICES, body).await.status(), 500);
    assert_eq!(owner.get(INVOICES).await.expect(200)["total"], 0);
}

/// `str.strip()` also takes the four separators U+001C to U+001F; `StringConstraints` does not.
#[actix_web::test]
async fn typed_text_loses_every_blank_that_python_strips() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = create_customer(&owner, "Blanks").await;
    let supplier = create_supplier(&owner, "Blank supplies").await;

    let invoice = create_invoice(&owner, &customer, "2026-07-01", "100.00", "Chair").await;
    let path = format!("{INVOICES}/{}", id_of(&invoice));
    for (note, kept) in [
        ("\u{1f}", Value::Null),
        ("\u{1c} Call first\u{1f}\n", json!("Call first")),
    ] {
        let body = json!({"note_internal": note});
        let saved = owner.patch(&path, body).await.expect(200);
        assert_eq!(saved["note_internal"], kept);
    }

    let reopen = format!("/api/v1/vat201/periods/{NOBODY}/reopen");
    let refused = owner.post(&reopen, json!({"reason": "\u{1c}\u{1f}"})).await;
    assert_eq!(refused.expect(400)["detail"], "reason is required");

    let accounts = account_ids(&owner).await;
    let rule = async |pattern: &str| {
        let body = json!({"pattern": pattern, "bank_account_id": accounts["1100"], "target_account_id": accounts["5000"]});
        owner.post("/api/v1/bank-rules", body).await
    };
    assert_eq!(
        rule("\u{1c}\u{1f}").await.expect(400)["detail"],
        "Pattern is required"
    );
    assert_eq!(
        rule("\u{1f}Rent\u{1c}").await.expect(201)["pattern"],
        "Rent"
    );

    let chair = sku("\u{1e}BLANKS");
    let chair = chair
        .with("our_barcode", "\u{1d}")
        .with("colour_name", "\u{1f}Plain\u{1c}");
    let chair = chair.create(&owner).await;
    assert_eq!(chair["our_barcode"], "csv:BLANKS");
    assert_eq!(chair["colour_name"], "Plain");
    let asked = owner.request(Method::GET, "/api/v1/skus");
    let found = asked.query(&[("q", "\u{1f}blanks\u{1c}")]).send().await;
    assert_eq!(list(&found.expect(200)).len(), 1);

    let bill = |reference: &str| {
        json!({
            "supplier_id": supplier, "supplier_ref": reference, "issue_date": "2026-07-01", "currency": "ZAR",
            "notes": "\u{1f}", "lines": [{"description": "Cloth", "qty": 1, "unit_amount": "10.00"}],
        })
    };
    let first = owner.post("/api/v1/bills", bill("REF-1")).await.expect(201);
    assert_eq!(first["notes"], Value::Null);
    let again = owner.post("/api/v1/bills", bill("\u{1f}REF-1\u{1c}")).await;
    assert_eq!(
        again.expect(409)["detail"],
        "This supplier invoice number is already on a bill."
    );
}

#[actix_web::test]
async fn purchasing_text_loses_every_blank_that_python_strips() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = json!({"name": "Blank imports", "default_currency": "USD"});
    let supplier = create_party(&owner, "suppliers", supplier).await;

    // Purchase orders.
    let supplier_id = id_of(&supplier);
    let order = raise_order(
        &owner,
        supplier_id,
        json!([loose_line("\u{1c}Table\u{1f}", 1, "500")]),
    );
    let order = order.await;
    assert_eq!(order["lines"][0]["description"], "Table");
    let notes = json!({
        "notes": "\u{1f}", "supplier_ref": "\u{1d}REF\u{1e}", "lines": [loose_line("Table\u{1d}", 1, "500")],
    });
    let changed = owner.patch(&order_path(&order), notes).await.expect(200);
    assert_eq!(changed["notes"], Value::Null);
    assert_eq!(changed["supplier_ref"], "REF");
    assert_eq!(changed["lines"][0]["description"], "Table");

    // Confirmed proformas.
    let payload = |number: &str| {
        json!({
            "supplier_id": supplier_id, "document_number": number, "document_date": "2026-04-01", "currency": "USD",
            "lines": [{"description": "\u{1f}Side table\u{1c}", "qty": 1, "unit_price": "500.00"}],
        })
    };
    let saved = confirm_proforma(&owner, &payload("\u{1f}PF-1\u{1c}"))
        .await
        .expect(200);
    assert_eq!(saved["proforma"]["invoice_number"], "PF-1");
    let again = confirm_proforma(&owner, &payload("\u{1e}pf-1")).await;
    assert_eq!(again.status(), 409, "{}", again.text());
}

#[actix_web::test]
async fn a_read_document_loses_every_blank_that_python_strips() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let name = json!({"name": "Blank imports"});
    let supplier = create_party(&owner, "suppliers", name).await;

    let mut document = read_proforma();
    document["supplier"]["name"] = json!("\u{1f}BLANK\u{1c}\u{1d}imports\u{1e}");
    document["supplier"]["vat_number"] = Value::Null;
    document["document_number"] = json!("\u{1f}PF-9\u{1c}");
    document["payment_terms"] = json!("\u{1f}");
    document["lines"][0]["description"] = json!("\u{1c}\u{1f}");
    let read = review(&app, &owner, &document).await;
    assert_eq!(read["supplier"]["supplier_id"], supplier["id"], "{read}");
    assert_eq!(read["document_number"], "PF-9");
    assert_eq!(read["payment_terms"], Value::Null);
    assert_eq!(read["lines"][0]["description"], "Untitled line");

    let hint = json!({"name": "\u{1f}", "design": "\u{1c}Reed\u{1f}", "fabric": "Oak"});
    model_answers(&app, &hint);
    let body = json!({"description": "\u{1f}Side table\u{1c}", "hint": "round", "supplier_code": "\u{1d}S-1\u{1e}"});
    let path = "/api/v1/document-intake/sku-suggestions";
    let suggested = owner.post(path, body).await.expect(200);
    assert_eq!(suggested["name"], "Side table", "{suggested}");
    assert_eq!(suggested["design"], "Reed");
    assert_eq!(suggested["supplier_ref"], "S-1");
}

#[actix_web::test]
async fn search_and_csv_text_lose_every_blank_that_python_strips() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    sku("SEARCHED").create(&owner).await;
    let search = async |words: &str| {
        let asked = owner.request(Method::GET, "/api/v1/search");
        asked.query(&[("q", words)]).send().await
    };
    let found = search("\u{1f}searched\u{1c}").await.expect(200);
    assert_eq!(list(&found["skus"]).len(), 1, "{found}");
    let refused = search("\u{1c}\u{1f}").await.expect(400);
    assert_eq!(refused["detail"], "Search query is required");

    for blank in ["", " \r\n\t", "\u{b}\u{c}", "\u{1c}\u{1f},\u{1d}\n"] {
        let request = owner.request(Method::POST, "/api/v1/imports/preview");
        let file = ("inventory", "stock.csv", "text/csv", blank.as_bytes());
        let refused = request.multipart(&[], &[file]).send().await.expect(400);
        assert_eq!(refused["detail"], "CSV file is empty", "{blank:?}");
    }
}

#[actix_web::test]
async fn one_item_too_many_is_the_only_fault_of_a_list() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let path = sku_path(&sku("LISTS").create(&owner).await);
    let bad = |count: usize| vec!["x"; count];

    let patched = async |count: usize| {
        let body = json!({"other_material_ids": bad(count)});
        owner.patch(&path, body).await
    };
    let prices = async |count: usize| {
        let path = format!("{path}/supplier-prices");
        owner.put(&path, json!({"rows": bad(count)})).await
    };
    let notes = async |count: usize| {
        let ids = vec![("invoice_id", "x"); count];
        let request = owner.request(Method::GET, "/api/v1/credit-notes");
        request.query(&ids).send().await
    };
    for (answer, place, most) in [
        (patched(21).await, json!(["body", "other_material_ids"]), 20),
        (prices(51).await, json!(["body", "rows"]), 50),
        (notes(101).await, json!(["query", "invoice_id"]), 100),
    ] {
        let (kind, found, message) = only_fault(&answer, "too many");
        assert_eq!((kind, &found), (json!("too_long"), &place));
        let length = most + 1;
        assert_eq!(
            message,
            format!("List should have at most {most} items after validation, not {length}")
        );
        let fault = &answer.json()["detail"][0];
        let told = json!({"field_type": "List", "max_length": most, "actual_length": length});
        assert_eq!(fault["ctx"], told);
        assert_eq!(list(&fault["input"]).len(), length);
    }
    // Up to the limit every item is judged.
    for answer in [patched(20).await, prices(50).await, notes(100).await] {
        let body = answer.expect(422);
        assert!(list(&body["detail"]).len() >= 20, "{body}");
    }
}

/// Python's `Decimal` shows the sign of an amount that rounds to nothing, and adds such amounts
/// up to a plain zero.
#[actix_web::test]
async fn amounts_about_zero_keep_the_sign_that_python_shows() {
    let app = TestApp::new().await;
    let owner = app.owner().await;

    let mut document = read_proforma();
    document["document_date"] = Value::Null;
    document["lines"] = json!([
        {"description": "Returned", "qty": "1", "unit_price": "-2.00", "discount_percent": "100", "line_total": "-0.004"},
        {"description": "Free", "qty": "1", "unit_price": "0.00"},
    ]);
    document["charges"] = json!([
        {"description": "Rounding", "amount": "-0.004"},
        {"description": "Courier", "amount": "0.004"},
    ]);
    document["subtotal"] = json!("-0.001");
    document["vat_total"] = Value::Null;
    let read = review(&app, &owner, &document).await;
    assert_eq!(read["lines"][0]["net_unit_price"], "-0.0000", "{read}");
    assert_eq!(read["lines"][0]["line_total"], "-0.00");
    assert_eq!(read["lines"][1]["net_unit_price"], "0.0000");
    assert_eq!(read["charges"][0]["amount"], "-0.00");
    assert_eq!(read["charges"][1]["amount"], "0.00");
    assert_eq!(read["subtotal"], "-0.00");
    assert_eq!(read["computed_total"], "0.00");
    let flags = list(&read["flags"]);
    let undated = flags.iter().find(|flag| flag["code"] == "date_missing");
    assert_eq!(
        undated.unwrap()["message"],
        "The document date was not read. Type it in before saving."
    );

    let csv = "Date,Narration,Account,Debit,Credit\n\
               2026-09-01,Nothing,5000,-0,(0.00)\n\
               2026-09-01,Nothing,1100,(0.00),-0\n";
    let file = ("file", "nothing.csv", "text/csv", csv.as_bytes());
    let request = owner.request(Method::POST, "/api/v1/journal-imports/preview");
    let shown = request.multipart(&[], &[file]).send().await.expect(200);
    for side in ["debit", "credit"] {
        let total = format!("{side}_total");
        assert_eq!(shown["lines"][0][format!("{side}_zar")], "-0.00", "{shown}");
        assert_eq!(shown["journals"][0][&total], "0.00", "{shown}");
        assert_eq!(shown[&total], "0.00");
    }
}
