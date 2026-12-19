//! Staff quote documents: QT numbering, Walk-in customer, Quote PDF labels.

use serde_json::{Value, json};

use crate::support::{
    Client, Response, TestApp,
    factories::{
        customers::retail_customer,
        ledger::{d, decimal},
        skus::priced_sku,
    },
};

const QUOTES: &str = "/api/v1/quotes";

// harness: proposed. `support::pdf::text(bytes)`, on `lopdf`: the text of every page joined
// with a newline, like `"\n".join(page.extract_text() for page in PdfReader(...).pages)`.
// Until it exists this fails loudly, so that no "not in the PDF" check passes by accident.
pub(crate) fn pdf_text(_pdf: &[u8]) -> String {
    panic!("harness: support::pdf::text does not exist yet")
}

async fn priced_sku_id(owner: &Client, our_ref: &str) -> String {
    let sku = priced_sku(owner, our_ref, "1000.00").await;
    sku["id"].as_str().unwrap().to_owned()
}

/// The quote line for one unit, with more fields.
fn one(sku_id: &str, extra: &[(&str, &str)]) -> Value {
    let mut line = json!({"sku_id": sku_id, "qty": 1});
    for (field, value) in extra {
        line[*field] = json!(value);
    }
    line
}

async fn quote(client: &Client, customer_id: &str, line: Value) -> Response {
    let body = json!({"customer_id": customer_id, "lines": [line]});
    client.post(QUOTES, body).await
}

async fn edit(client: &Client, path: &str, line: Value) -> Response {
    client.patch(path, json!({"lines": [line]})).await
}

#[track_caller]
fn assert_money(document: &Value, field: &str, expected: &str) {
    assert_eq!(decimal(&document[field]), d(expected), "{field}");
}

#[track_caller]
fn assert_refused(response: &Response, detail: &str) {
    assert_eq!(response.expect(403)["detail"], detail);
}

#[actix_web::test]
async fn test_named_customer_quote_and_pdf_says_quote() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = retail_customer(&owner, "Quote Named").await;
    let sku_id = priced_sku_id(&owner, "QT-NAMED").await;
    let created = quote(
        &owner,
        &customer_id,
        one(&sku_id, &[("notes", "Boucle fabric")]),
    )
    .await
    .expect(201);
    let path = format!("{QUOTES}/{}", created["id"].as_str().unwrap());
    let sent = owner
        .post(&format!("{path}/mark-sent"), Value::Null)
        .await
        .expect(200);
    assert_eq!(sent["status"], "sent");

    let pdf = owner.get(&format!("{path}/pdf")).await;
    assert_eq!(pdf.status(), 200);
    let text = pdf_text(pdf.bytes());
    assert!(text.contains("Quote"));
    assert!(text.contains("Quote no."));
    assert!(!text.contains("Invoice no."));
    assert!(!text.contains("Tax invoice"));
}

#[actix_web::test]
async fn test_quote_requires_customer() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sku_id = priced_sku_id(&owner, "QT-NOCUST").await;
    let body = json!({"lines": [{"sku_id": sku_id, "qty": 1}]});
    assert_eq!(owner.post(QUOTES, body).await.status(), 422);
}

/// Unit price overrides are owner-only. Discounts are covered separately.
#[actix_web::test]
async fn test_only_owner_can_change_quote_unit_price() {
    let no_override = "Price override permission (sales.price_override) required for QT-OWNER";
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sku_id = priced_sku_id(&owner, "QT-OWNER").await;
    let customer_id = retail_customer(&owner, "Quote Owner Retail").await;
    let line = one(&sku_id, &[]);
    let at = |price: &str| one(&sku_id, &[("unit_ex_vat", price)]);

    let overridden = quote(&owner, &customer_id, at("750.00")).await.expect(201);
    let path = format!("{QUOTES}/{}", overridden["id"].as_str().unwrap());
    assert_money(&overridden["lines"][0], "unit_ex_vat", "750.00");

    let till = app.sign_in("till@example.com").await;
    let matched = quote(&till, &customer_id, at("1000.00")).await.expect(201);
    assert_money(&matched["lines"][0], "unit_ex_vat", "1000.00");
    let omitted = quote(&till, &customer_id, line.clone()).await.expect(201);
    assert_money(&omitted["lines"][0], "unit_ex_vat", "1000.00");
    assert_refused(&quote(&till, &customer_id, at("750.00")).await, no_override);
    assert_refused(&edit(&till, &path, at("700.00")).await, no_override);
    let till_keep = edit(&till, &path, at("1000.00")).await.expect(200);
    assert_money(&till_keep["lines"][0], "unit_ex_vat", "1000.00");

    let owner_edit = edit(&owner, &path, at("700.00")).await.expect(200);
    assert_money(&owner_edit["lines"][0], "unit_ex_vat", "700.00");

    for email in ["buyer@example.com", "books@example.com"] {
        let colleague = app.sign_in(email).await;
        assert_refused(
            &quote(&colleague, &customer_id, at("1.00")).await,
            "Forbidden",
        );
        assert_refused(&edit(&colleague, &path, at("1.00")).await, "Forbidden");
    }

    let warehouse = app.sign_in("warehouse@example.com").await;
    let me = warehouse.get("/api/v1/auth/me").await.expect(200);
    assert!(
        me["permissions"]
            .as_array()
            .unwrap()
            .contains(&json!("sales.quotes"))
    );
    let discounted = one(&sku_id, &[("discount_percent", "10")]);
    let body = quote(&warehouse, &customer_id, discounted)
        .await
        .expect(201);
    assert_money(&body["lines"][0], "unit_ex_vat", "1000.00");
    assert_money(&body["lines"][0], "discount_percent", "10.00");
    assert_money(&body, "subtotal_ex_vat", "900.00");
    assert_refused(
        &quote(&warehouse, &customer_id, at("1.00")).await,
        no_override,
    );
}

/// Gives a built-in role the key no screen can add to it.
fn grant_sales_quotes(app: &TestApp, slug: &str) {
    let role = app.rows("SELECT id FROM roles WHERE slug = $1", &[slug]);
    assert_eq!(role.len(), 1, "no role {slug}");
    app.sql(
        "INSERT INTO role_permissions (role_id, key) VALUES ($1::uuid, 'sales.quotes')
         ON CONFLICT DO NOTHING",
        &[role[0]["id"].as_str().unwrap()],
    );
}

/// There is no whole-quote discount. The percent is per line and does not change unit price.
#[actix_web::test]
async fn test_quote_line_discount_by_role() {
    let no_override = "Price override permission (sales.price_override) required for QT-DISC";
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sku_id = priced_sku_id(&owner, "QT-DISC").await;
    let customer_id = retail_customer(&owner, "Quote Discount Retail").await;
    let off = |percent: &str| one(&sku_id, &[("discount_percent", percent)]);
    let cheap_and_off = || {
        one(
            &sku_id,
            &[("unit_ex_vat", "750.00"), ("discount_percent", "10")],
        )
    };

    let owned = quote(&owner, &customer_id, cheap_and_off())
        .await
        .expect(201);
    let path = format!("{QUOTES}/{}", owned["id"].as_str().unwrap());
    assert_money(&owned["lines"][0], "unit_ex_vat", "750.00");
    assert_money(&owned["lines"][0], "discount_percent", "10.00");
    assert_money(&owned, "subtotal_ex_vat", "675.00");
    assert_money(&owned, "total_inc_vat", "776.25");

    let till = app.sign_in("till@example.com").await;
    let body = quote(&till, &customer_id, off("10")).await.expect(201);
    assert_money(&body["lines"][0], "unit_ex_vat", "1000.00");
    assert_money(&body["lines"][0], "discount_percent", "10.00");
    assert_money(&body, "subtotal_ex_vat", "900.00");
    assert_money(&body, "total_inc_vat", "1035.00");
    assert_refused(
        &quote(&till, &customer_id, cheap_and_off()).await,
        no_override,
    );
    let till_edit = edit(&till, &path, off("5")).await.expect(200);
    assert_money(&till_edit["lines"][0], "unit_ex_vat", "750.00");
    assert_money(&till_edit["lines"][0], "discount_percent", "5.00");
    assert_money(&till_edit, "subtotal_ex_vat", "712.50");

    let warehouse = app.sign_in("warehouse@example.com").await;
    let me = warehouse.get("/api/v1/auth/me").await.expect(200);
    assert!(
        me["permissions"]
            .as_array()
            .unwrap()
            .contains(&json!("sales.quotes"))
    );
    let body = quote(&warehouse, &customer_id, off("10")).await.expect(201);
    assert_money(&body["lines"][0], "discount_percent", "10.00");
    assert_money(&body["lines"][0], "unit_ex_vat", "1000.00");
    let cheap = one(&sku_id, &[("unit_ex_vat", "800.00")]);
    assert_refused(&quote(&warehouse, &customer_id, cheap).await, no_override);

    for slug in ["buyer", "books"] {
        grant_sales_quotes(&app, slug);
        let colleague = app.sign_in(&format!("{slug}@example.com")).await;
        assert_refused(
            &quote(&colleague, &customer_id, off("10")).await,
            "Discount permission (till.discount) required for QT-DISC",
        );
        let plain = quote(&colleague, &customer_id, one(&sku_id, &[]))
            .await
            .expect(201);
        assert_money(&plain["lines"][0], "discount_percent", "0.00");
        assert_money(&plain["lines"][0], "unit_ex_vat", "1000.00");
        // Keeping the saved discount needs no authority; giving a new one does.
        edit(&colleague, &path, off("5")).await.expect(200);
        assert_eq!(edit(&colleague, &path, off("7")).await.status(), 403);
    }

    let accepted = owner
        .post(&format!("{path}/accept"), json!({}))
        .await
        .expect(200);
    // The order keeps the list unit and the discount, not a discounted unit (ADR 0001).
    assert_money(&accepted["lines"][0], "unit_ex_vat", "750.00");
    assert_money(&accepted["lines"][0], "discount_percent", "5.00");
    assert_money(&accepted, "subtotal_ex_vat", "712.50");
    let stored = owner.get(&path).await.json();
    assert_money(&stored["lines"][0], "unit_ex_vat", "750.00");
    assert_money(&stored["lines"][0], "discount_percent", "5.00");
}
