//! Settings caps and wholesale pricing.

use actix_web::http::Method;
use serde_json::{Value, json};

use crate::support::{
    Client, Response, TestApp,
    factories::{
        purchasing::{LANDING_FILES, create_supplier, receive},
        skus::sku,
        transfers::complete_transfer,
    },
};

const ORDERS: &str = "/api/v1/purchase-orders";

async fn cap(owner: &Client, field: &str, value: &str) {
    owner
        .patch("/api/v1/settings", json!({field: value}))
        .await
        .expect(200);
}

/// A supplier who invoices in this currency. Returns the ID.
async fn supplier_in(owner: &Client, name: &str, currency: &str) -> String {
    let body = json!({"name": name, "default_currency": currency});
    let supplier = owner.post("/api/v1/suppliers", body).await.expect(201);
    supplier["id"].as_str().unwrap().to_owned()
}

/// Orders one of a SKU at this factory price.
async fn order(client: &Client, supplier_id: &str, sku: &Value, price: &str) -> Value {
    let body = json!({
        "supplier_id": supplier_id,
        "lines": [{"sku_id": sku["id"], "qty": 1, "factory_unit_amount": price}],
    });
    client.post(ORDERS, body).await.expect(201)
}

async fn on_water(client: &Client, order: &Value) -> Response {
    let path = format!("{ORDERS}/{}/on-water", order["id"].as_str().unwrap());
    client.request(Method::POST, &path).send().await
}

async fn land(client: &Client, order: &Value, suffix: &str, fx: &str, amount: &str) -> Response {
    let [factory, freight, clearance] =
        ["FAC", "FRE", "CLR"].map(|prefix| format!("{prefix}-{suffix}"));
    let path = format!("{ORDERS}/{}/land", order["id"].as_str().unwrap());
    let fields = [
        ("fx_to_zar", fx),
        ("factory_invoice_number", factory.as_str()),
        ("factory_amount", amount),
        ("factory_currency", "USD"),
        ("freight_invoice_number", &freight),
        ("freight_amount", "1.00"),
        ("freight_currency", "ZAR"),
        ("clearance_invoice_number", &clearance),
        ("clearance_amount", "1.00"),
        ("clearance_currency", "ZAR"),
    ];
    let form = client.request(Method::POST, &path);
    form.multipart(&fields, &LANDING_FILES).send().await
}

#[actix_web::test]
async fn test_till_discount_cap_409_without_manage() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    cap(&owner, "max_till_discount_percent", "10.00").await;
    let item = receive(&app, &owner, "CAP-TILL", 2, "Kramerville").await;
    let sku_id = item["id"].as_str().unwrap();
    owner
        .patch(
            &format!("/api/v1/skus/{sku_id}"),
            json!({"retail_ex_vat": "1000.00", "wholesale_ex_vat": "800.00"}),
        )
        .await
        .expect(200);
    let kramerville = app.location_id(&owner, "Kramerville").await;
    let bedford = app.location_id(&owner, "Bedfordview").await;
    complete_transfer(&owner, &kramerville, &bedford, sku_id, 2).await;

    let till = app.staff("till-po@example.com", "till").await;
    let sale = json!({
        "location_id": bedford,
        "lines": [{"sku_id": sku_id, "qty": 1, "discount_percent": "15"}],
        "tender": "cash",
    });
    let blocked = till.post("/api/v1/till/sales", sale.clone()).await;
    assert_eq!(blocked.status(), 409, "{}", blocked.text());
    let allowed = owner.post("/api/v1/till/sales", sale).await;
    assert_eq!(allowed.status(), 201, "{}", allowed.text());
}

#[actix_web::test]
async fn test_po_threshold_pending_approval_for_buyer() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    cap(&owner, "po_approval_threshold_zar", "100.00").await;
    let supplier = create_supplier(&owner, "Cap Supplier").await;
    let item = sku("CAP-PO").create(&owner).await;
    let buyer = app.staff("buyer-po@example.com", "buyer").await;

    let pending = order(&buyer, &supplier, &item, "500.00").await;
    assert_eq!(pending["status"], "pending_approval");
    let allowed = order(&owner, &supplier, &item, "500.00").await;
    assert_eq!(allowed["status"], "open");
}

#[actix_web::test]
async fn test_po_threshold_converts_factory_currency_to_zar() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    cap(&owner, "po_approval_threshold_zar", "1000.00").await;
    let in_dollars = supplier_in(&owner, "USD Cap Supplier", "USD").await;
    let dollar_item = sku("CAP-USD").create(&owner).await;
    let in_rand = supplier_in(&owner, "ZAR Cap Supplier", "ZAR").await;
    let rand_item = sku("CAP-ZAR").create(&owner).await;
    let buyer = app.staff("buyer-po@example.com", "buyer").await;

    // 80 USD looks under 1000 if compared raw; no prior FX → pending approval.
    let no_rate = order(&buyer, &in_dollars, &dollar_item, "80.00").await;
    assert_eq!(no_rate["status"], "pending_approval");
    order(&buyer, &in_rand, &rand_item, "80.00").await;

    let seed = order(&owner, &in_dollars, &dollar_item, "10.00").await;
    on_water(&owner, &seed).await.expect(200);
    land(&owner, &seed, "CAP", "18.00", "10.00")
        .await
        .expect(200);

    // 50 USD * 18 = 900 ZAR, under 1000.
    order(&buyer, &in_dollars, &dollar_item, "50.00").await;
    // 80 USD * 18 = 1440 ZAR, over 1000.
    let over = order(&buyer, &in_dollars, &dollar_item, "80.00").await;
    assert_eq!(over["status"], "pending_approval");
    assert_eq!(on_water(&buyer, &over).await.status(), 409);
}

#[actix_web::test]
async fn test_po_threshold_rechecks_land_fx() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    cap(&owner, "po_approval_threshold_zar", "1000.00").await;
    let supplier = supplier_in(&owner, "USD Land Cap Supplier", "USD").await;
    let item = sku("CAP-LAND-USD").create(&owner).await;
    let seed = order(&owner, &supplier, &item, "10.00").await;
    on_water(&owner, &seed).await.expect(200);
    land(&owner, &seed, "SEED", "18.00", "10.00")
        .await
        .expect(200);

    let buyer = app.staff("buyer-po@example.com", "buyer").await;
    let created = order(&buyer, &supplier, &item, "50.00").await;
    let afloat = on_water(&buyer, &created).await;
    assert_eq!(afloat.status(), 200, "{}", afloat.text());

    // 50 USD * 25 = 1250 ZAR: the landing rate takes it over the threshold.
    let blocked = land(&buyer, &created, "LAND", "25.00", "50.00").await;
    assert_eq!(blocked.status(), 409, "{}", blocked.text());
    let allowed = land(&owner, &created, "LAND", "25.00", "50.00").await;
    assert_eq!(allowed.status(), 200, "{}", allowed.text());
}

async fn order_for_quantity(
    client: &Client,
    supplier_id: &str,
    item: &Value,
    qty: i64,
    price: &str,
) -> Value {
    let order = client
        .post(
            ORDERS,
            json!({
                "supplier_id": supplier_id,
                "lines": [{"sku_id": item["id"], "qty": qty, "factory_unit_amount": price}],
            }),
        )
        .await
        .expect(201);
    let path = format!("{ORDERS}/{}", order["id"].as_str().unwrap());
    let saved = client.get(&path).await.expect(200);
    assert_eq!(saved["status"], order["status"]);
    let stored_price = match price {
        "50" | "50.000000000000000000000000001" => "50.0000",
        "25" | "25.000000000000000000000000001" => "25.0000",
        "99999999999999.9999" => "99999999999999.9999",
        _ => panic!("missing price control: {price}"),
    };
    assert_eq!(saved["lines"][0]["factory_unit_amount"], stored_price);
    order
}

#[actix_web::test]
async fn po_creation_uses_exact_weights_before_storing_four_place_amounts() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let buyer = app.staff("buyer-exact@example.com", "buyer").await;
    cap(&owner, "po_approval_threshold_zar", "100.00").await;
    let item = sku("CAP-EXACT").create(&owner).await;
    let zar = supplier_in(&owner, "Local exact supplier", "ZAR").await;
    let usd = supplier_in(&owner, "Imported exact supplier", "USD").await;
    let seed = order(&owner, &usd, &item, "10.00").await;
    on_water(&owner, &seed).await.expect(200);
    land(&owner, &seed, "EXACT", "2.000000", "10.00")
        .await
        .expect(200);

    for (supplier, equal, above) in [
        (&zar, "50", "50.000000000000000000000000001"),
        (&usd, "25", "25.000000000000000000000000001"),
    ] {
        let at_cap = order_for_quantity(&buyer, supplier, &item, 2, equal).await;
        assert_eq!(at_cap["status"], "open");
        let bypass = order_for_quantity(&owner, supplier, &item, 2, above).await;
        assert_eq!(bypass["status"], "open");
        let over = order_for_quantity(&buyer, supplier, &item, 2, above).await;
        // The legacy decimal context rounds both amounts to 100 before comparison.
        if std::env::var_os("FO_BRIDGE").is_some() {
            assert_eq!(over["status"], "open");
        } else {
            assert_eq!(over["status"], "pending_approval");
            on_water(&buyer, &over).await.expect(409);
        }
    }
}

#[actix_web::test]
async fn po_creation_can_compare_a_converted_total_wider_than_a_fixed_decimal() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let buyer = app.staff("buyer-wide@example.com", "buyer").await;
    cap(&owner, "po_approval_threshold_zar", "100.00").await;
    let item = sku("CAP-WIDE").create(&owner).await;
    let supplier = supplier_in(&owner, "Wide supplier", "USD").await;
    let seed = order(&owner, &supplier, &item, "1.00").await;
    on_water(&owner, &seed).await.expect(200);
    land(&owner, &seed, "WIDE", "1000000.000000", "1.00")
        .await
        .expect(200);
    let order = order_for_quantity(
        &buyer,
        &supplier,
        &item,
        2_000_000_000,
        "99999999999999.9999",
    )
    .await;
    assert_eq!(order["status"], "pending_approval");
}

#[actix_web::test]
async fn po_creation_sums_both_line_orders_and_uses_the_latest_positive_rate() {
    let app = TestApp::new().await;
    app.fakes().clock.freeze("2026-10-15T08:00:00Z");
    let owner = app.owner().await;
    let buyer = app.staff("buyer-sum@example.com", "buyer").await;
    cap(&owner, "po_approval_threshold_zar", "100.00").await;
    let first = sku("CAP-SUM-A").create(&owner).await;
    let second = sku("CAP-SUM-B").create(&owner).await;
    let usd = supplier_in(&owner, "Imported cap supplier", "USD").await;
    for (suffix, rate, status) in [
        ("OLDER", "1.00", "open"),
        ("LATEST", "2.00", "pending_approval"),
    ] {
        let seed = order(&owner, &usd, &first, "10.00").await;
        on_water(&owner, &seed).await.expect(200);
        land(&owner, &seed, suffix, rate, "10.00").await.expect(200);
        let control = order(&buyer, &usd, &first, "60.00").await;
        assert_eq!(control["status"], status);
        app.fakes().clock.advance(chrono::TimeDelta::minutes(1));
    }
    let zar = supplier_in(&owner, "Local cap supplier", "ZAR").await;
    for (supplier, left, right) in [
        (&zar, "40", "60.000000000000000000000000001"),
        (&usd, "20", "30.000000000000000000000000001"),
    ] {
        let mut lines = [
            json!({"sku_id": first["id"], "qty": 1, "factory_unit_amount": left}),
            json!({"sku_id": second["id"], "qty": 1, "factory_unit_amount": right}),
        ];
        for _ in 0..2 {
            let placed = buyer
                .post(ORDERS, json!({"supplier_id":supplier, "lines":lines}))
                .await
                .expect(201);
            let expected = if std::env::var_os("FO_BRIDGE").is_some() {
                "open"
            } else {
                "pending_approval"
            };
            assert_eq!(placed["status"], expected);
            lines.reverse();
        }
    }
}
