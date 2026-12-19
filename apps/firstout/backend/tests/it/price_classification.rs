//! Customer classification selects the SKU price and the VAT display.

use serde_json::{Value, json};

use crate::{
    quotes::pdf_text,
    support::{
        Client, TestApp,
        factories::{
            customers::customer,
            ledger::{d, decimal},
            portal::portal_client,
            price_lists::price_list,
            purchasing::receive,
            skus::priced_sku,
            till::SALES,
            transfers::complete_transfer,
        },
    },
};

const QUOTES: &str = "/api/v1/quotes";
const INVOICES: &str = "/api/v1/invoices";

/// Python's `_stock_sku_at_bedford`: retail R1000, wholesale R800, moved by the owner.
async fn stock_at_bedford(
    app: &TestApp,
    owner: &Client,
    our_ref: &str,
    quantity: i64,
) -> (String, String) {
    let item = receive(app, owner, our_ref, quantity, "Kramerville").await;
    let sku_id = item["id"].as_str().unwrap().to_owned();
    set_prices(
        owner,
        &sku_id,
        json!({"retail_ex_vat": "1000.00", "wholesale_ex_vat": "800.00"}),
    )
    .await;
    let kramerville = app.location_id(owner, "Kramerville").await;
    let bedford = app.location_id(owner, "Bedfordview").await;
    complete_transfer(owner, &kramerville, &bedford, &sku_id, quantity).await;
    (sku_id, bedford)
}

async fn set_prices(owner: &Client, sku_id: &str, prices: Value) {
    owner
        .patch(&format!("/api/v1/skus/{sku_id}"), prices)
        .await
        .expect(200);
}

async fn classified(owner: &Client, classification: &str) -> String {
    let body = customer(&format!("Class {classification}"))
        .with("price_classification", classification)
        .create(owner)
        .await;
    assert_eq!(body["price_classification"], classification);
    let kind = if classification == "Retail" {
        "retail"
    } else {
        "trade"
    };
    assert_eq!(body["customer_type"], kind);
    body["id"].as_str().unwrap().to_owned()
}

async fn quote(client: &Client, customer_id: &str, sku_id: &str) -> Value {
    let body = json!({"customer_id": customer_id, "lines": [{"sku_id": sku_id, "qty": 1}]});
    client.post(QUOTES, body).await.expect(201)
}

async fn invoice(client: &Client, customer_id: &str, sku_id: &str, description: &str) -> Value {
    let body = json!({
        "customer_id": customer_id,
        "issue_date": "2026-10-21",
        "lines": [{"description": description, "qty": 1, "sku_id": sku_id}],
    });
    client.post(INVOICES, body).await.expect(201)
}

/// A cash sale of one unit; without a customer it is a walk-in.
async fn sell(till: &Client, location_id: &str, customer_id: Option<&str>, sku_id: &str) -> Value {
    let mut body = json!({
        "location_id": location_id,
        "lines": [{"sku_id": sku_id, "qty": 1, "discount_percent": "0"}],
        "tender": "cash",
    });
    if let Some(customer_id) = customer_id {
        body["customer_id"] = json!(customer_id);
    }
    till.post(SALES, body).await.expect(201)
}

/// A draft sales order without a staff member: Python calls `SalesOrdersService.create_draft`,
/// whose only route is the trade portal. The portal serves trade customers only, so a Retail
/// customer is one for as long as it takes; the price follows the classification, not that.
async fn draft_order(app: &TestApp, owner: &Client, customer_id: &str, sku_id: &str) -> Value {
    let set_type = |kind: &str| {
        app.sql(
            "UPDATE customers SET customer_type = $2 WHERE id = $1::uuid",
            &[customer_id, kind],
        )
    };
    let path = format!("/api/v1/customers/{customer_id}");
    let before = owner.get(&path).await.expect(200);
    set_type("trade");
    let email = format!("{customer_id}@trade.example");
    let subject = format!("user_{}", customer_id.replace('-', ""));
    let portal = portal_client(app, owner, customer_id, &subject, &email).await;
    let placed = portal
        .post(
            "/api/v1/portal/orders",
            json!({"lines": [{"sku_id": sku_id, "qty": 1}]}),
        )
        .await
        .expect(201);
    set_type(before["customer_type"].as_str().unwrap());
    // The portal hides staff-only warnings: read the order as staff.
    order(owner, &placed).await
}

async fn order(owner: &Client, order: &Value) -> Value {
    owner
        .get(&format!("/api/v1/orders/{}", order["id"].as_str().unwrap()))
        .await
        .expect(200)
}

#[track_caller]
fn assert_priced(document: &Value, unit_ex_vat: &str, include_vat: bool) {
    assert_eq!(
        decimal(&document["lines"][0]["unit_ex_vat"]),
        d(unit_ex_vat)
    );
    assert_eq!(document["lines"][0]["price_warning"], Value::Null);
    assert_eq!(document["prices_include_vat"], include_vat);
}

#[actix_web::test]
async fn test_each_classification_prices_till_quote_invoice_and_order() {
    let tiers = [
        ("Stockist", "700.00", false),
        ("Wholesale", "800.00", false),
        ("Decorator", "900.00", false),
        ("Retail", "1000.00", true),
    ];
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, bedford_id) = stock_at_bedford(&app, &owner, "CLASS-TIER", 8).await;
    set_prices(
        &owner,
        &sku_id,
        json!({
            "stockist_ex_vat": "700.00",
            "wholesale_ex_vat": "800.00",
            "decorator_ex_vat": "900.00",
            "retail_ex_vat": "1000.00",
        }),
    )
    .await;
    let mut customers = Vec::new();
    for (classification, expected, include_vat) in tiers {
        let customer_id = classified(&owner, classification).await;
        assert_priced(
            &quote(&owner, &customer_id, &sku_id).await,
            expected,
            include_vat,
        );
        assert_priced(
            &invoice(&owner, &customer_id, &sku_id, classification).await,
            expected,
            include_vat,
        );
        assert_priced(
            &draft_order(&app, &owner, &customer_id, &sku_id).await,
            expected,
            include_vat,
        );
        customers.push((customer_id, expected, include_vat));
    }

    let till = app.staff("till-po@example.com", "till").await;
    for (customer_id, expected, include_vat) in &customers {
        let sale = sell(&till, &bedford_id, Some(customer_id), &sku_id).await;
        assert_priced(&sale, expected, *include_vat);
        if *expected == "1000.00" {
            assert_eq!(decimal(&sale["subtotal_ex_vat"]), d("1000.00"));
            assert_eq!(decimal(&sale["vat_amount"]), d("150.00"));
            assert_eq!(decimal(&sale["total_inc_vat"]), d("1150.00"));
        }
    }

    let walk_in = sell(&till, &bedford_id, None, &sku_id).await;
    assert_eq!(decimal(&walk_in["lines"][0]["unit_ex_vat"]), d("1000.00"));
    assert_eq!(walk_in["prices_include_vat"], true);
}

#[actix_web::test]
async fn test_retail_pdf_shows_inclusive_unit_and_same_vat_totals() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sku = priced_sku(&owner, "VAT-RETAIL", "1000.00").await;
    let sku_id = sku["id"].as_str().unwrap();
    let customer_id = classified(&owner, "Retail").await;
    let body = quote(&owner, &customer_id, sku_id).await;
    assert_eq!(body["subtotal_ex_vat"], "1000.00");
    assert_eq!(body["vat_amount"], "150.00");
    assert_eq!(body["total_inc_vat"], "1150.00");
    assert_eq!(body["lines"][0]["unit_ex_vat"], "1000.00");
    let pdf = owner
        .get(&format!("{QUOTES}/{}/pdf", body["id"].as_str().unwrap()))
        .await;
    assert_eq!(pdf.status(), 200);
    let text = pdf_text(pdf.bytes());
    for expected in [
        "Unit incl. VAT",
        "1150.00",
        "Unit prices incl. VAT",
        "150.00",
    ] {
        assert!(text.contains(expected), "{expected}: {text}");
    }

    let body = invoice(&owner, &customer_id, sku_id, "Retail chair").await;
    assert_eq!(body["subtotal_ex_vat"], "1000.00");
    assert_eq!(body["vat_amount"], "150.00");
    assert_eq!(body["total_inc_vat"], "1150.00");
    let pdf = owner
        .get(&format!("{INVOICES}/{}/pdf", body["id"].as_str().unwrap()))
        .await;
    assert_eq!(pdf.status(), 200);
    let text = pdf_text(pdf.bytes());
    for expected in ["Unit incl. VAT", "1150.00", "Unit prices incl. VAT"] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
}

#[actix_web::test]
async fn test_wholesale_pdf_shows_exclusive_unit() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sku = priced_sku(&owner, "VAT-WHOLESALE", "1000.00").await;
    let sku_id = sku["id"].as_str().unwrap();
    set_prices(&owner, sku_id, json!({"wholesale_ex_vat": "800.00"})).await;
    let customer_id = classified(&owner, "Wholesale").await;
    let body = quote(&owner, &customer_id, sku_id).await;
    assert_eq!(body["lines"][0]["unit_ex_vat"], "800.00");
    assert_eq!(body["prices_include_vat"], false);
    assert_eq!(body["total_inc_vat"], "920.00");
    let pdf = owner
        .get(&format!("{QUOTES}/{}/pdf", body["id"].as_str().unwrap()))
        .await;
    let text = pdf_text(pdf.bytes());
    for expected in [
        "Unit excl. VAT",
        "800.00",
        "Unit prices excl. VAT",
        "920.00",
    ] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
}

#[actix_web::test]
async fn test_missing_tier_falls_back_to_retail_with_a_warning() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, bedford_id) = stock_at_bedford(&app, &owner, "CLASS-FALLBACK", 4).await;
    set_prices(
        &owner,
        &sku_id,
        json!({
            "stockist_ex_vat": null,
            "wholesale_ex_vat": "50.00",
            "decorator_ex_vat": null,
            "retail_ex_vat": "1000.00",
        }),
    )
    .await;
    let customer_id = classified(&owner, "Stockist").await;
    let warning = |document: &Value| {
        let line = &document["lines"][0];
        assert_eq!(decimal(&line["unit_ex_vat"]), d("1000.00"));
        line["price_warning"].as_str().unwrap().to_owned()
    };

    let quoted = warning(&quote(&owner, &customer_id, &sku_id).await);
    assert!(quoted.contains("Stockist price is missing"), "{quoted}");
    assert!(quoted.contains("Retail"), "{quoted}");

    let invoiced = warning(&invoice(&owner, &customer_id, &sku_id, "Fallback").await);
    assert!(invoiced.contains("using Retail price"), "{invoiced}");

    let till = app.staff("till-po@example.com", "till").await;
    let sold = warning(&sell(&till, &bedford_id, Some(&customer_id), &sku_id).await);
    assert!(sold.contains("using Retail price"), "{sold}");
}

#[actix_web::test]
async fn test_reprice_drafts_waits_for_confirm_and_leaves_invoices() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sku = priced_sku(&owner, "REPRICE", "1000.00").await;
    let sku_id = sku["id"].as_str().unwrap();
    set_prices(
        &owner,
        sku_id,
        json!({"wholesale_ex_vat": "800.00", "decorator_ex_vat": "600.00"}),
    )
    .await;
    let customer_id = classified(&owner, "Wholesale").await;

    let path = |root: &str, record: &Value| format!("{root}/{}", record["id"].as_str().unwrap());
    let draft = path(QUOTES, &quote(&owner, &customer_id, sku_id).await);
    let sent = path(QUOTES, &quote(&owner, &customer_id, sku_id).await);
    owner
        .post(&format!("{sent}/mark-sent"), Value::Null)
        .await
        .expect(200);
    let issued = invoice(&owner, &customer_id, sku_id, "Issued").await;
    assert_eq!(issued["lines"][0]["unit_ex_vat"], "800.00");
    let issued = path(INVOICES, &issued);
    let ordered = draft_order(&app, &owner, &customer_id, sku_id).await;
    assert_eq!(decimal(&ordered["lines"][0]["unit_ex_vat"]), d("800.00"));

    let changed = owner
        .patch(
            &format!("/api/v1/customers/{customer_id}"),
            json!({"price_classification": "Decorator"}),
        )
        .await
        .expect(200);
    assert_eq!(changed["price_classification"], "Decorator");
    assert_eq!(changed["draft_quote_count"], 1);
    assert_eq!(changed["draft_sales_order_count"], 1);

    for path in [&draft, &sent, &issued] {
        let still = owner.get(path).await.json();
        assert_eq!(still["lines"][0]["unit_ex_vat"], "800.00", "{path}");
    }
    let still = order(&owner, &ordered).await;
    assert_eq!(decimal(&still["lines"][0]["unit_ex_vat"]), d("800.00"));

    let repriced = owner
        .post(
            &format!("/api/v1/customers/{customer_id}/reprice-drafts"),
            Value::Null,
        )
        .await
        .expect(200);
    assert_eq!(repriced, json!({"quotes": 1, "sales_orders": 1}));

    let after = owner.get(&draft).await.json();
    assert_eq!(after["lines"][0]["unit_ex_vat"], "600.00");
    assert_eq!(after["prices_include_vat"], false);
    for path in [&sent, &issued] {
        let after = owner.get(path).await.json();
        assert_eq!(after["lines"][0]["unit_ex_vat"], "800.00", "{path}");
    }
    let after = order(&owner, &ordered).await;
    assert_eq!(decimal(&after["lines"][0]["unit_ex_vat"]), d("600.00"));
}

/// Old Cin7 Tier 4 stored the inc-VAT figure as if it were ex VAT.
#[actix_web::test]
async fn test_cin7_tier_4_list_does_not_override_classification() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, bedford_id) = stock_at_bedford(&app, &owner, "CIN7-TIER4", 4).await;
    let cin7 = price_list(&owner, "Cin7 Tier 4", &[(&sku_id, "1150.00")]).await;
    let handmade = price_list(&owner, "Counter special", &[(&sku_id, "650.00")]).await;
    let on_list = async |name: &str, classification: &str, list_id: &str| {
        customer(name)
            .with("price_classification", classification)
            .with("price_list_id", list_id)
            .create_id(&owner)
            .await
    };
    let retail = on_list("Retail on Cin7 Tier 4", "Retail", &cin7).await;
    let wholesale = on_list("Wholesale on Cin7 Tier 4", "Wholesale", &cin7).await;
    let special = on_list("Retail on a hand-made list", "Retail", &handmade).await;

    let quoted = quote(&owner, &retail, &sku_id).await;
    assert_eq!(quoted["lines"][0]["unit_ex_vat"], "1000.00");
    assert_eq!(quoted["lines"][0]["price_warning"], Value::Null);
    assert_eq!(quoted["prices_include_vat"], true);

    let invoiced = invoice(&owner, &retail, &sku_id, "Tier 4 ignored").await;
    assert_eq!(invoiced["lines"][0]["unit_ex_vat"], "1000.00");

    let quoted = quote(&owner, &wholesale, &sku_id).await;
    assert_eq!(quoted["lines"][0]["unit_ex_vat"], "800.00");
    assert_eq!(quoted["prices_include_vat"], false);

    let quoted = quote(&owner, &special, &sku_id).await;
    assert_eq!(quoted["lines"][0]["unit_ex_vat"], "650.00");

    let till = app.staff("till-po@example.com", "till").await;
    let sale = sell(&till, &bedford_id, Some(&retail), &sku_id).await;
    assert_eq!(sale["lines"][0]["unit_ex_vat"], "1000.00");
    assert_eq!(sale["prices_include_vat"], true);
}
