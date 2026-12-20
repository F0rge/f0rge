//! Sale line pricing on every sale document, over HTTP.

use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        customers::customer,
        laybys::layby_payload,
        price_lists::price_list,
        purchasing::receive,
        roles::create_role,
        skus::{opening_sku, priced_sku, sku},
        stock::on_hand,
        till::{PRICE_PREVIEW, SALES},
    },
    pdf,
};

const QUOTES: &str = "/api/v1/quotes";

fn id(record: &Value) -> &str {
    record["id"].as_str().unwrap()
}

/// `body` with another field set.
fn with(body: &Value, field: &str, value: impl Into<Value>) -> Value {
    let mut changed = body.clone();
    changed[field] = value.into();
    changed
}

#[actix_web::test]
async fn test_till_uses_assigned_price_without_repricing_stock_and_rechecks_preview() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let item = receive(&app, &owner, "PRICE-LIST-ITEM", 3, "Bedfordview").await;
    let sku_id = id(&item);
    let tiers = json!({"wholesale_ex_vat": "240.00", "retail_ex_vat": "320.00"});
    let missing = sku("PRICE-LIST-MISSING").create(&owner).await;
    for sku_id in [sku_id, id(&missing)] {
        owner
            .patch(&format!("/api/v1/skus/{sku_id}"), tiers.clone())
            .await
            .expect(200);
    }
    let list = owner
        .post(
            "/api/v1/price-lists",
            json!({"name": "Approved trade prices", "till_require_listed_price": true}),
        )
        .await
        .expect(201);
    assert_eq!(list["till_require_listed_price"], true);
    let item_path = format!("/api/v1/price-lists/{}/items", id(&list));
    let set_listed = async |price: &str| {
        owner
            .put(&item_path, json!({"sku_id": sku_id, "unit_ex_vat": price}))
            .await
            .expect(200)
    };
    let customer_id = customer("Trade test account")
        .with("price_classification", "Wholesale")
        .with("price_list_id", id(&list))
        .create_id(&owner)
        .await;

    let line = json!({"sku_id": sku_id, "qty": 2, "discount_percent": 15});
    let request = json!({"customer_id": customer_id, "lines": [line]});
    let bedfordview = app.location_id(&owner, "Bedfordview").await;
    let preview = async |body: &Value| owner.post(PRICE_PREVIEW, body.clone()).await;
    assert_eq!(preview(&request).await.status(), 409);
    set_listed("270.00").await;
    let body = preview(&request).await.expect(200);
    assert_eq!(body["price_list_name"], "Approved trade prices");
    assert_eq!(body["classification"], "Wholesale");
    assert_eq!(body["lines"][0]["source"], "price_list");
    assert_eq!(body["lines"][0]["unit_ex_vat"], "270.00");
    assert_eq!(on_hand(&owner, sku_id, &bedfordview).await, 3.0);

    let unlisted = json!({"sku_id": id(&missing), "qty": 1});
    let mixed = preview(&with(&request, "lines", json!([line, unlisted]))).await;
    assert_eq!(mixed.status(), 409);
    assert!(mixed.text().contains("PRICE-LIST-MISSING"));

    set_listed("275.49").await;
    let sale = with(
        &with(&request, "location_id", bedfordview.as_str()),
        "tender",
        "cash",
    );
    let changed = owner
        .post(
            SALES,
            with(&sale, "price_revision", body["price_revision"].clone()),
        )
        .await;
    assert_eq!(changed.status(), 409);
    assert!(
        changed.text().contains("Prices changed"),
        "{}",
        changed.text()
    );
    assert_eq!(on_hand(&owner, sku_id, &bedfordview).await, 3.0);

    let current = preview(&request).await.expect(200);
    assert_eq!(current["subtotal_ex_vat"], "468.33");
    assert_eq!(current["vat_amount"], "70.25");
    assert_eq!(current["total_inc_vat"], "538.58");
    let posted = owner
        .post(
            SALES,
            with(&sale, "price_revision", current["price_revision"].clone()),
        )
        .await
        .expect(201);
    for key in ["subtotal_ex_vat", "vat_amount", "total_inc_vat"] {
        assert_eq!(posted[key], current[key], "{key}");
    }
    assert_eq!(on_hand(&owner, sku_id, &bedfordview).await, 1.0);
    let unchanged = owner.get(&format!("/api/v1/skus/{sku_id}")).await.json();
    for key in ["wholesale_ex_vat", "retail_ex_vat"] {
        assert_eq!(unchanged[key], tiers[key], "{key}");
    }
}

#[actix_web::test]
async fn test_existing_optional_list_still_falls_back_with_preview_warning() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let item = priced_sku(&owner, "PRICE-FALLBACK", "100.00").await;
    let list_id = price_list(&owner, "Optional prices", &[]).await;
    let customer_id = customer("Optional list account")
        .with("price_list_id", list_id)
        .create_id(&owner)
        .await;
    let cart = json!({
        "customer_id": customer_id,
        "lines": [{"sku_id": item["id"], "qty": 1}],
    });
    let note = |document: &Value| {
        document["lines"][0]["price_warning"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let preview = owner.post(PRICE_PREVIEW, cart.clone()).await.expect(200);
    assert_eq!(preview["lines"][0]["source"], "retail");
    assert!(note(&preview).contains("No price in Optional prices"));
    assert_eq!(preview["total_inc_vat"], "115.00");

    // Staff see the price-list note; the customer's PDF never names the internal list.
    let saved = owner.post(QUOTES, cart).await.expect(201);
    assert!(note(&saved).contains("No price in Optional prices"));
    let pdf = owner.get(&format!("{QUOTES}/{}/pdf", id(&saved))).await;
    assert_eq!(pdf.status(), 200);
    let text = pdf::text(pdf.bytes());
    assert!(text.contains("PRICE-FALLBACK"), "{text}");
    assert!(!text.contains("Optional prices"), "{text}");
}

/// Laybys follow Sale line pricing: price list, then tier, then Retail (ADR 0001).
#[actix_web::test]
async fn test_layby_prices_from_the_customers_price_list() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, bedford_id) =
        super::laybys::stocked_layby_sku(&app, &owner, "LAYBY-LIST", 2).await;
    let list_id = price_list(&owner, "Layby trade list", &[(&sku_id, "800.00")]).await;
    let customer_id = customer("Layby list account")
        .with("price_list_id", list_id)
        .create_id(&owner)
        .await;

    let preview = owner
        .post(
            "/api/v1/laybys/preview",
            json!({"customer_id": customer_id, "lines": [{"sku_id": sku_id, "qty": 1}]}),
        )
        .await
        .expect(200);
    assert_eq!(preview["lines"][0]["unit_ex_vat"], "800.00");
    assert_eq!(preview["lines"][0]["source"], "price_list");
    assert_eq!(preview["total_inc_vat"], "920.00");

    let created = owner
        .post(
            "/api/v1/laybys",
            layby_payload(&customer_id, &bedford_id, &sku_id, "100.00"),
        )
        .await
        .expect(201);
    assert_eq!(created["lines"][0]["unit_ex_vat"], "800.00");
    assert_eq!(created["total_inc_vat"], preview["total_inc_vat"]);
}

/// Discount authority is the till.discount permission, never a role slug (ADR 0002).
#[actix_web::test]
async fn test_custom_role_with_till_discount_discounts_a_quote_but_cannot_override() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let item = priced_sku(&owner, "QUOTE-DESK", "33.33").await;
    let customer_id = customer("Quote desk account").create_id(&owner).await;
    let role = create_role(&owner, "Quote desk", &["sales.quotes", "till.discount"]).await;
    let desk = app
        .staff("quote-desk@example.com", role["slug"].as_str().unwrap())
        .await;

    let line = json!({"sku_id": item["id"], "qty": 3, "discount_percent": "10"});
    let cart = |line: &Value| json!({"customer_id": customer_id, "lines": [line]});
    let quote = desk.post(QUOTES, cart(&line)).await.expect(201);
    // Rounded once per line: R33.33 × 3 less 10% is R89.99 (R90.00 when the unit was rounded).
    assert_eq!(quote["subtotal_ex_vat"], "89.99");
    assert_eq!(quote["lines"][0]["unit_ex_vat"], "33.33");

    let cheaper = cart(&with(&line, "unit_ex_vat", "30.00"));
    let preview = desk
        .post(&format!("{QUOTES}/preview"), cheaper.clone())
        .await
        .expect(200);
    assert_eq!(preview["lines"][0]["blocked_by"], "sales.price_override");
    let refused = desk.post(QUOTES, cheaper).await;
    assert_eq!(refused.status(), 403);
    assert!(refused.detail().contains("sales.price_override"));
}

async fn preview_line(client: &Client, customer_id: &str, line: &Value) -> Value {
    let preview = client
        .post(
            &format!("{QUOTES}/preview"),
            json!({"customer_id": customer_id, "lines": [line]}),
        )
        .await
        .expect(200);
    preview["lines"][0].clone()
}

/// A user without stock.cost.view cannot probe average cost through a preview.
#[actix_web::test]
async fn test_cost_warnings_never_follow_an_input_the_caller_may_not_set() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location = app.location_id(&owner, "Bedfordview").await;
    let item = opening_sku(
        &owner,
        "COST-ORACLE",
        &location,
        2,
        "5137.50",
        Some("50000.00"),
    )
    .await;
    let sku_id = id(&item);
    let customer_id = customer("Cost oracle account").create_id(&owner).await;
    let below_cost = json!({"sku_id": sku_id, "qty": 1, "unit_ex_vat": "1500.00"});
    let deep_discount = json!({"sku_id": sku_id, "qty": 1, "discount_percent": "90"});

    // The owner sees cost: the override and the 90% discount are below it.
    for line in [&below_cost, &deep_discount] {
        let shown = preview_line(&owner, &customer_id, line).await;
        let warning = shown["suspect_price_warning"].as_str().unwrap();
        assert!(warning.contains("below average cost"), "{warning}");
    }

    let warehouse = app.sign_in("warehouse@example.com").await;
    let refused = preview_line(&warehouse, &customer_id, &below_cost).await;
    assert_eq!(refused["blocked_by"], "sales.price_override");
    assert_eq!(refused["suspect_price_warning"], Value::Null);
    assert_eq!(refused["unit_ex_vat"], "50000.00");
    assert_eq!(refused["ex_vat"], "50000.00");
    // A discount the warehouse may give is judged on the unit before it, never on cost.
    let discounted = preview_line(&warehouse, &customer_id, &deep_discount).await;
    assert_eq!(discounted["blocked_by"], Value::Null);
    assert_eq!(discounted["suspect_price_warning"], Value::Null);
    assert_eq!(discounted["ex_vat"], "5000.00");
}

#[actix_web::test]
async fn test_invoice_preview_refuses_a_typed_unit_on_a_product_line() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let item = sku("INV-TYPED").create(&owner).await;
    let customer_id = customer("Typed unit account").create_id(&owner).await;
    let line =
        json!({"description": "Typed", "sku_id": item["id"], "qty": 1, "unit_ex_vat": "1.00"});
    let preview = owner
        .post(
            "/api/v1/invoices/preview",
            json!({"customer_id": customer_id, "lines": [line]}),
        )
        .await;
    assert_eq!(preview.status(), 422);
}

/// A saved override belongs to the customer it was given to (ADR 0002).
#[actix_web::test]
async fn test_changing_a_quotes_customer_prices_its_lines_afresh() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let item = priced_sku(&owner, "QUOTE-MOVE", "1000.00").await;
    let mut customers = Vec::new();
    for name in ["Quote move A", "Quote move B", "Quote move C"] {
        customers.push(customer(name).create_id(&owner).await);
    }
    let line = json!({"sku_id": item["id"], "qty": 1});
    let cheaper = with(&line, "unit_ex_vat", "700.00");
    let quote = owner
        .post(
            QUOTES,
            json!({"customer_id": customers[0], "lines": [cheaper]}),
        )
        .await
        .expect(201);
    let path = format!("{QUOTES}/{}", id(&quote));

    let till = app.sign_in("till@example.com").await;
    let moved = till
        .patch(&path, json!({"customer_id": customers[1], "lines": [line]}))
        .await
        .expect(200);
    assert_eq!(moved["lines"][0]["unit_ex_vat"], "1000.00");

    // The owner may override prices anyway, so the saved price moves with the quote.
    owner
        .patch(&path, json!({"lines": [cheaper]}))
        .await
        .expect(200);
    let moved = owner
        .patch(&path, json!({"customer_id": customers[2], "lines": [line]}))
        .await
        .expect(200);
    assert_eq!(moved["lines"][0]["unit_ex_vat"], "700.00");
}
