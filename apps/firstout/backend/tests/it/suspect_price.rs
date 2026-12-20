//! Suspect unit prices warn, and they never block the document or leak cost.

use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        customers::customer,
        skus::{opening_sku, priced_sku},
        till::SALES,
        values::{dec, decimal},
    },
    pdf,
};

const RESTRICTED: &str = "Price looks wrong (R1 or below cost) – check with the owner";
const QUOTES: &str = "/api/v1/quotes";

async fn customer_of(client: &Client, name: &str, classification: &str) -> String {
    customer(name)
        .with("price_classification", classification)
        .create_id(client)
        .await
}

async fn quote(client: &Client, customer_id: &str, line: Value) -> Value {
    let body = json!({"customer_id": customer_id, "lines": [line]});
    client.post(QUOTES, body).await.expect(201)
}

#[track_caller]
fn warning(document: &Value) -> &str {
    document["lines"][0]["suspect_price_warning"]
        .as_str()
        .unwrap()
}

#[actix_web::test]
async fn test_quote_warns_for_placeholder_below_cost_and_a_normal_price() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    let sku = opening_sku(&owner, "SUS-MIX", &location_id, 2, "1500.00", Some("0.87")).await;
    let one = json!({"sku_id": sku["id"], "qty": 1});
    let priced = owner
        .patch(
            &format!("/api/v1/skus/{}", sku["id"].as_str().unwrap()),
            json!({"stockist_ex_vat": "400.00", "wholesale_ex_vat": "2000.00", "retail_ex_vat": "0.87"}),
        )
        .await
        .expect(200);
    assert_eq!(decimal(&priced["average_unit_cost_zar"]), dec("1500.00"));
    assert_eq!(priced["stockist_below_cost"], true);
    assert_eq!(priced["wholesale_below_cost"], false);
    assert_eq!(priced["retail_below_cost"], true);

    let stockist = customer_of(&owner, "Suspect Stockist", "Stockist").await;
    let below = quote(&owner, &stockist, one.clone()).await;
    assert_eq!(decimal(&below["lines"][0]["unit_ex_vat"]), dec("400.00"));
    assert_eq!(
        warning(&below),
        "Unit price R400.00 excl. VAT is below average cost R1500.00 excl. VAT."
    );

    let retail = customer_of(&owner, "Suspect Retail", "Retail").await;
    let placeholder = quote(&owner, &retail, one.clone()).await;
    assert_eq!(
        decimal(&placeholder["lines"][0]["unit_ex_vat"]),
        dec("0.87")
    );
    assert_eq!(
        warning(&placeholder),
        "Unit price R1.00 incl. VAT (R0.87 excl.) is R1.00 excl. VAT or below \
         and below average cost R1500.00 excl. VAT."
    );

    let wholesale = customer_of(&owner, "Suspect Wholesale", "Wholesale").await;
    let healthy = quote(&owner, &wholesale, one).await;
    assert_eq!(decimal(&healthy["lines"][0]["unit_ex_vat"]), dec("2000.00"));
    assert_eq!(healthy["lines"][0]["suspect_price_warning"], Value::Null);

    let pdf = owner
        .get(&format!("{QUOTES}/{}/pdf", below["id"].as_str().unwrap()))
        .await;
    assert_eq!(pdf.status(), 200);
    let text = pdf::text(pdf.bytes());
    assert!(!text.contains("average cost"));
    assert!(!text.contains("check with the owner"));
}

#[actix_web::test]
async fn test_manual_override_still_warns_and_quote_is_not_blocked() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sku = priced_sku(&owner, "SUS-EDIT", "2000.00").await;
    let customer_id = customer_of(&owner, "Suspect Override", "Retail").await;
    let created = quote(
        &owner,
        &customer_id,
        json!({"sku_id": sku["id"], "qty": 1, "unit_ex_vat": "1.00"}),
    )
    .await;
    assert_eq!(decimal(&created["lines"][0]["unit_ex_vat"]), dec("1.00"));
    assert_eq!(
        warning(&created),
        "Unit price R1.15 incl. VAT (R1.00 excl.) is R1.00 excl. VAT or below. Check this price."
    );
}

#[actix_web::test]
async fn test_restricted_role_sees_the_warning_without_the_cost() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    let sku = opening_sku(
        &owner,
        "SUS-HIDE",
        &location_id,
        1,
        "1500.00",
        Some("2500.00"),
    )
    .await;
    let sku_path = format!("/api/v1/skus/{}", sku["id"].as_str().unwrap());
    owner
        .patch(&sku_path, json!({"stockist_ex_vat": "400.00"}))
        .await
        .expect(200);
    let customer_id = customer_of(&owner, "Suspect Hidden", "Stockist").await;
    let created = quote(&owner, &customer_id, json!({"sku_id": sku["id"], "qty": 1})).await;
    let quote_path = format!("{QUOTES}/{}", created["id"].as_str().unwrap());
    assert!(warning(&created).contains("1500.00"));

    let accepted = owner
        .post(
            &format!("{quote_path}/accept"),
            json!({"hold_stock": false}),
        )
        .await
        .expect(200);
    assert!(warning(&accepted).contains("1500.00"));

    let invoice = owner
        .post(
            "/api/v1/invoices",
            json!({
                "customer_id": customer_id,
                "issue_date": "2026-10-27",
                "lines": [{"description": "Hidden cost", "qty": 1, "sku_id": sku["id"]}],
            }),
        )
        .await
        .expect(201);
    assert!(warning(&invoice).contains("1500.00"));

    let till = app.sign_in("till@example.com").await;
    let response = till.get(&sku_path).await;
    let body = response.expect(200);
    assert_eq!(body["average_unit_cost_zar"], Value::Null);
    assert_eq!(body["stockist_below_cost"], true);
    assert!(!response.text().contains("1500"));

    let order_path = format!("/api/v1/orders/{}", accepted["id"].as_str().unwrap());
    let invoice_path = format!("/api/v1/invoices/{}", invoice["id"].as_str().unwrap());
    for path in [quote_path, order_path, invoice_path] {
        let document = till.get(&path).await.expect(200);
        // The text has no figure in it, so it cannot leak R1500.
        assert_eq!(warning(&document), RESTRICTED, "{path}");
    }
}

#[actix_web::test]
async fn test_till_sale_warns_and_still_completes() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let bedford_id = app.location_id(&owner, "Bedfordview").await;
    let sku = opening_sku(&owner, "SUS-TILL", &bedford_id, 2, "1500.00", Some("0.87")).await;
    let till = app.staff("till-po@example.com", "till").await;
    let sale = till
        .post(
            SALES,
            json!({
                "location_id": bedford_id,
                "lines": [{"sku_id": sku["id"], "qty": 1, "discount_percent": "0"}],
                "tender": "cash",
            }),
        )
        .await
        .expect(201);
    assert_eq!(decimal(&sale["lines"][0]["unit_ex_vat"]), dec("0.87"));
    assert_eq!(warning(&sale), RESTRICTED);
}

#[actix_web::test]
async fn test_weighted_cost_flags_and_warnings_turn_exactly_at_the_half_cent() {
    use crate::support::factories::{skus::sku, stock::put_on_hand};

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let till = app.sign_in("till@example.com").await;
    let customer_id = customer_of(&owner, "Half-cent customer", "Stockist").await;
    let list = owner
        .post("/api/v1/price-lists", json!({"name": "Half cent"}))
        .await
        .expect(201);
    let items = format!("/api/v1/price-lists/{}/items", list["id"].as_str().unwrap());

    for (reference, low, high, text, below) in [
        (
            "BELOW-HALF",
            "9500000000.0001",
            "9500000000",
            "1000000000.004999999999999999",
            false,
        ),
        (
            "AT-HALF",
            "9500000000",
            "9500000000",
            "1000000000.0050",
            true,
        ),
        (
            "ABOVE-HALF",
            "9500000000",
            "9500000000.0001",
            "1000000000.005000000000000001",
            true,
        ),
    ] {
        let item = sku(reference).create(&owner).await;
        let sku_id = item["id"].as_str().unwrap();
        let path = format!("/api/v1/skus/{sku_id}");
        let tiers = ["stockist", "wholesale", "decorator", "retail"];
        let mut prices = json!({});
        for tier in tiers {
            prices[format!("{tier}_ex_vat")] = json!("1000000000.00");
        }
        owner.patch(&path, prices).await.expect(200);
        put_on_hand(&app, sku_id, "Kramerville", low, "1000000000.0049");
        put_on_hand(&app, sku_id, "Bedfordview", high, "1000000000.0051");

        let seen = owner.get(&path).await.expect(200);
        assert_eq!(seen["average_unit_cost_zar"], text);
        let masked = till.get(&path).await.expect(200);
        assert_eq!(masked["average_unit_cost_zar"], Value::Null);
        for tier in tiers {
            let flag = format!("{tier}_below_cost");
            assert_eq!(seen[&flag], below, "{text} owner {flag}");
            assert_eq!(masked[&flag], below, "{text} till {flag}");
        }
        let stock = owner.get(&format!("{path}/overview")).await.expect(200);
        assert_eq!(stock["stock"]["unit_cost_zar"], text);

        let item = json!({"sku_id": sku_id, "unit_ex_vat": "1000000000.00"});
        let list = owner.put(&items, item).await.expect(200);
        let row = crate::support::row(&list["items"], "sku_id", sku_id);
        assert_eq!(row["below_average_cost"], below, "{text}");

        let preview = owner.post(
            "/api/v1/invoices/preview",
            json!({"customer_id": customer_id, "lines": [{"sku_id": sku_id, "qty": 1, "description": reference}]}),
        ).await.expect(200);
        let message = preview["lines"][0]["suspect_price_warning"].as_str();
        let expected = below.then_some(
            "Unit price R1000000000.00 excl. VAT is below average cost R1000000000.01 excl. VAT.",
        );
        assert_eq!(message, expected, "{text}");
    }
}
