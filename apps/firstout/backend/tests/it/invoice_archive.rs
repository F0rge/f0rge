//! Manual invoices built like the till, staff archiving, and the invoices workspace.

use std::collections::BTreeMap;

use rust_decimal::Decimal;
use serde_json::{Value, json};

use crate::support::{
    Client, Response, TestApp,
    factories::{
        books::lock_period,
        customers::create_customer,
        invoices::{free_line, imported_invoice},
        till::{SALES, line, stocked},
        values::{day, dec, decimal, text},
    },
};

const INVOICES: &str = "/api/v1/invoices";
const WORKSPACE: &str = "/api/v1/record-workspaces/invoices/query";

/// The request for an invoice issued today, with other fields on top.
fn invoice_body(customer_id: &str, lines: &Value, more: Value) -> Value {
    let mut body = json!({"customer_id": customer_id, "issue_date": day(0), "lines": lines});
    body.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    body
}

async fn invoice(client: &Client, customer_id: &str, lines: &Value, more: Value) -> Value {
    client
        .post(INVOICES, invoice_body(customer_id, lines, more))
        .await
        .expect(201)
}

fn path_of(invoice: &Value) -> String {
    format!("{INVOICES}/{}", text(&invoice["id"]))
}

async fn act(client: &Client, invoice: &Value, action: &str) -> Response {
    let path = format!("{}/{action}", path_of(invoice));
    client.post(&path, Value::Null).await
}

async fn summary(client: &Client) -> Value {
    client.get(&format!("{INVOICES}/summary")).await.expect(200)
}

/// The IDs of the workspace's first 100 rows, with other fields of the query on top.
async fn ids(client: &Client, more: Value) -> Vec<Value> {
    let mut query = json!({"limit": 100});
    query
        .as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    let page = client.post(WORKSPACE, query).await.expect(200);
    let items = page["items"].as_array().unwrap().iter();
    items.map(|row| row["id"].clone()).collect()
}

#[actix_web::test]
async fn test_manual_invoice_prices_sku_and_free_text_lines_like_the_till() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location = app.location_id(&owner, "Bedfordview").await;
    let sofa = stocked(&owner, "INV-MAN-SOFA", &location).await;
    let delivery = stocked(&owner, "INV-MAN-DELIVERY", &location).await;
    owner
        .patch(
            &format!("/api/v1/skus/{}", &delivery),
            json!({"exclude_from_commission": true}),
        )
        .await
        .expect(200);
    let customer_id = create_customer(&owner, "Manual invoice buyer").await;
    let staff = owner
        .post("/api/v1/sales-staff", json!({"name": "Lerato"}))
        .await
        .expect(201);
    let lines = json!([
        {"description": "Sofa", "sku_id": sofa, "qty": 2, "discount_percent": "10"},
        {"description": "Delivery", "sku_id": delivery, "qty": 1},
        free_line("Assembly", 3, "25.50"),
    ]);

    // As at the till: once colleagues are on the list, the invoice names one.
    let missing = owner
        .post(INVOICES, invoice_body(&customer_id, &lines, json!({})))
        .await;
    assert_eq!(missing.status(), 400);
    assert!(missing.detail().contains("sales colleague"));

    let priced = owner
        .post(
            &format!("{INVOICES}/preview"),
            json!({"customer_id": customer_id, "lines": lines}),
        )
        .await
        .expect(200);
    // Every line is listed, in cart order: the browser never prices a line itself.
    let previewed = priced["lines"].as_array().unwrap();
    let sku_ids: Vec<&Value> = previewed
        .iter()
        .map(|line| line.get("sku_id").unwrap())
        .collect();
    assert_eq!(json!(sku_ids), json!([sofa, delivery, null]));
    let amounts: Vec<&Value> = previewed.iter().map(|line| &line["ex_vat"]).collect();
    assert_eq!(amounts, ["180.00", "100.00", "76.50"]);
    assert_eq!(decimal(&priced["subtotal_ex_vat"]), dec("356.50")); // 180 + 100 + 76.50

    let more = json!({
        "sales_staff_id": staff["id"],
        "note_printed": "Deliver after 2pm",
        "note_internal": "Paid deposit in store",
    });
    let invoice = invoice(&owner, &customer_id, &lines, more).await;
    assert_eq!(
        decimal(&invoice["subtotal_ex_vat"]),
        decimal(&priced["subtotal_ex_vat"])
    );
    assert_eq!(
        decimal(&invoice["total_inc_vat"]),
        decimal(&priced["total_inc_vat"])
    );
    assert_eq!(invoice["on_account"], true);
    assert_eq!(invoice["status"], "on_statement");
    assert_eq!(invoice["source"], "manual");
    assert_eq!(invoice["is_archived"], false);
    assert_eq!(invoice["sales_staff_name"], "Lerato");
    assert_eq!(invoice["note_printed"], "Deliver after 2pm");
    assert!(text(&invoice["due_date"]) >= text(&invoice["issue_date"]));
    let issued: Vec<_> = invoice["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| {
            (
                text(&line["description"]),
                line.get("sku_id").unwrap().clone(),
                decimal(&line["unit_ex_vat"]),
                decimal(&line["discount_percent"]),
                decimal(&line["ex_vat"]),
                line["exclude_from_commission"].as_bool().unwrap(),
            )
        })
        .collect();
    let zero = Decimal::ZERO;
    assert_eq!(
        issued,
        [
            // The list unit and the discount, not a discounted unit (ADR 0001).
            (
                "Sofa",
                json!(sofa),
                dec("100"),
                dec("10"),
                dec("180"),
                false
            ),
            (
                "Delivery",
                json!(delivery),
                dec("100"),
                zero,
                dec("100"),
                true
            ),
            (
                "Assembly",
                Value::Null,
                dec("25.50"),
                zero,
                dec("76.50"),
                false
            ),
        ]
    );
}

#[actix_web::test]
async fn test_already_paid_records_the_payment_with_method_and_reference() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = create_customer(&owner, "Paid invoice buyer").await;
    let lines = json!([free_line("Fitting", 1, "200.00")]);
    let payment = json!({"tender": "eft", "reference": " EFT-123 ", "paid_on": day(0)});
    let more = json!({"due_date": day(5), "payment": payment});
    let invoice = invoice(&owner, &customer_id, &lines, more).await;
    assert_eq!(invoice["status"], "paid");
    assert_eq!(invoice["on_account"], false);
    assert_eq!(invoice["due_date"], day(5));
    assert_eq!(decimal(&invoice["balance"]), Decimal::ZERO);

    let path = format!("/api/v1/payments?invoice_id={}", text(&invoice["id"]));
    let payments = owner.get(&path).await.expect(200);
    let [payment] = payments["items"].as_array().unwrap().as_slice() else {
        panic!("{payments}")
    };
    assert_eq!(payment["tender"], "eft");
    assert_eq!(payment["reference"], "EFT-123");
    assert_eq!(
        decimal(&payment["amount"]),
        decimal(&invoice["total_inc_vat"])
    );

    let more = json!({"due_date": day(-1)});
    let early = owner
        .post(INVOICES, invoice_body(&customer_id, &lines, more))
        .await;
    assert_eq!(early.status(), 422);
}

#[actix_web::test]
async fn test_archive_restore_lifecycle_status_filters_and_kpis() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = create_customer(&owner, "Archive buyer").await;
    let repair = json!([free_line("Repair", 1, "100.00")]);
    let dates = json!({"issue_date": day(-10), "due_date": day(-1)});
    let overdue = invoice(&owner, &customer_id, &repair, dates).await;
    let cushions = json!([free_line("Cushions", 1, "50.00")]);
    let payment = json!({"payment": {"tender": "card", "paid_on": day(0)}});
    let paid = invoice(&owner, &customer_id, &cushions, payment).await;
    let location = app.location_id(&owner, "Bedfordview").await;
    let chair = stocked(&owner, "INV-ARCH-CHAIR", &location).await;
    let lines = [line(&chair, 1, "0")];
    let sale = owner
        .post(
            SALES,
            json!({"location_id": location, "lines": lines, "tender": "card"}),
        )
        .await
        .expect(201);
    let till_id = text(&sale["invoice_id"]);
    let imported = imported_invoice(
        &app,
        "CIN7-ARCHIVE-1",
        &customer_id,
        "Imported line",
        ["100", "15", "115"],
    );

    let rows = owner
        .post(WORKSPACE, json!({"limit": 100}))
        .await
        .expect(200);
    let sources: BTreeMap<&str, (&str, &str)> = rows["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            let shown = (text(&row["source"]), text(&row["status"]));
            (text(&row["id"]), shown)
        })
        .collect();
    assert_eq!(
        sources,
        BTreeMap::from([
            (text(&overdue["id"]), ("manual", "overdue")),
            (text(&paid["id"]), ("manual", "paid")),
            (till_id, ("till", "paid")),
            (imported.as_str(), ("imported", "unknown")),
        ])
    );
    let filter = json!({"field": "status", "operator": "eq", "value": "overdue"});
    assert_eq!(
        ids(&owner, json!({"filters": [filter]})).await,
        [overdue["id"].clone()]
    );

    let kpis = summary(&owner).await;
    assert_eq!(kpis["outstanding_count"], 1);
    assert_eq!(kpis["overdue_count"], 1);
    assert_eq!(decimal(&kpis["outstanding_zar"]), dec("115.00"));
    assert_eq!(kpis["on_statement_count"], 0);
    assert_eq!(kpis["paid_this_month_count"], 2);

    let archived = act(&owner, &overdue, "archive").await.expect(200);
    assert_eq!(archived["is_archived"], true);
    assert!(!text(&archived["archived_at"]).is_empty());
    assert_eq!(act(&owner, &overdue, "archive").await.status(), 400);
    assert!(!ids(&owner, json!({})).await.contains(&overdue["id"]));
    assert_eq!(
        ids(&owner, json!({"lifecycle": "archived"})).await,
        [overdue["id"].clone()]
    );
    let page = owner.post(WORKSPACE, json!({})).await.expect(200);
    assert_eq!(page["counts"], json!({"active": 3, "archived": 1}));
    // Still owed and still in the books: archiving only hides it from the list.
    assert_eq!(summary(&owner).await["overdue_count"], 1);
    let payment = json!({
        "direction": "in",
        "invoice_id": overdue["id"],
        "amount": "10.00",
        "currency": "ZAR",
        "paid_on": day(0),
    });
    owner.post("/api/v1/payments", payment).await.expect(201);

    let refused = owner
        .post(&format!("{INVOICES}/{imported}/archive"), Value::Null)
        .await;
    assert_eq!(refused.status(), 409);
    let restored = act(&owner, &overdue, "restore").await.expect(200);
    assert_eq!(restored["is_archived"], false);
    assert_eq!(act(&owner, &overdue, "restore").await.status(), 400);

    let till = app.staff("till-invoices@example.com", "till").await;
    assert_eq!(act(&till, &overdue, "archive").await.status(), 403);
    let preview = json!({"customer_id": customer_id, "lines": repair});
    let preview = till.post(&format!("{INVOICES}/preview"), preview).await;
    assert_eq!(preview.status(), 403);
    // Reading invoices stays open to staff.
    let kpis = till.get(&format!("{INVOICES}/summary")).await;
    assert_eq!(kpis.status(), 200);
    assert_eq!(till.post(WORKSPACE, json!({})).await.status(), 200);
}

#[actix_web::test]
async fn test_line_discounts_need_the_till_discount_permission() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = create_customer(&owner, "Discount buyer").await;
    let books = app.staff("books-invoices@example.com", "books").await;
    let plain = free_line("Repair", 1, "100.00");
    let mut discounted = plain.clone();
    discounted["discount_percent"] = json!("5");
    let body = invoice_body(&customer_id, &json!([discounted]), json!({}));
    assert_eq!(books.post(INVOICES, body).await.status(), 403);
    invoice(&books, &customer_id, &json!([plain]), json!({})).await;
}

#[actix_web::test]
async fn test_product_lines_cannot_carry_a_typed_unit() {
    // A typed unit on a SKU line would bypass the till.discount check on discount_percent.
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location = app.location_id(&owner, "Bedfordview").await;
    let sofa = stocked(&owner, "INV-TYPED-SOFA", &location).await;
    let customer_id = create_customer(&owner, "Typed unit buyer").await;
    let lines = json!([
        {"description": "Sofa", "sku_id": sofa, "qty": 1, "unit_ex_vat": "1.00"},
    ]);

    let preview = owner
        .post(
            &format!("{INVOICES}/preview"),
            json!({"customer_id": customer_id, "lines": lines}),
        )
        .await;
    let created = owner
        .post(INVOICES, invoice_body(&customer_id, &lines, json!({})))
        .await;
    for response in [preview, created] {
        assert_eq!(response.status(), 422, "{}", response.text());
        assert!(response.text().contains("priced from the catalogue"));
    }
}

#[actix_web::test]
async fn test_already_paid_invoice_and_payment_commit_together() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = create_customer(&owner, "Atomic buyer").await;
    let repair = json!([free_line("Repair", 1, "100.00")]);
    let due = json!({"due_date": day(30)});
    let on_account = invoice(&owner, &customer_id, &repair, due).await;
    let before = summary(&owner).await;
    assert_eq!(before["on_statement_count"], 1);
    assert_eq!(before["outstanding_count"], 1);
    assert_eq!(
        decimal(&before["on_statement_zar"]),
        decimal(&on_account["total_inc_vat"])
    );

    lock_period(&owner, "2024-02-01", "2024-02-29").await;
    let fitting = json!([free_line("Fitting", 1, "200.00")]);
    let body = |paid_on: &str| {
        let payment = json!({"tender": "eft", "paid_on": paid_on});
        let more = json!({"issue_date": "2024-01-10", "payment": payment});
        invoice_body(&customer_id, &fitting, more)
    };

    // The invoice date is open but the payment date is locked: nothing is created.
    let refused = owner.post(INVOICES, body("2024-02-10")).await;
    assert_eq!(refused.status(), 409, "{}", refused.text());
    let early = owner.post(INVOICES, body("2024-01-09")).await;
    assert_eq!(early.status(), 422);
    assert!(early.text().contains("Paid on"));
    assert_eq!(ids(&owner, json!({})).await, [on_account["id"].clone()]);
    assert_eq!(summary(&owner).await, before);
}
