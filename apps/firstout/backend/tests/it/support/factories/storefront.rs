//! The shop's side of the storefront API, Python's helpers in `test_ops_commerce_orders.py`.

use super::skus::sku;
use crate::support::Client;
use crate::support::TestApp;
use chrono::DateTime;
use chrono::SecondsFormat;
use chrono::TimeDelta;
use chrono::Utc;
use firstout_backend::config::Config;
use serde_json::Value;
use serde_json::json;

const TOKEN: &str = "storefront-test-token";

/// One chair at 1 150.00, paid and for delivery, with two in stock at Kramerville. Python's
/// `_paid_order_payload(fixture_tag=tag)`; returns the order and the SKU's ID. The company is
/// the home business.
pub async fn paid_order(app: &TestApp, owner: &Client, tag: &str) -> (Value, String) {
    let name = format!("Storefront chair {tag}");
    let buyer = format!("Ada Storefront {tag}");
    let our_ref = format!("STOREFRONT-CHAIR-{tag}");
    let chair = sku(&our_ref)
        .with("name", name.as_str())
        .with("design", name.as_str())
        .with("fabric", "Oak")
        .with(
            "opening_location_id",
            app.location_id(owner, "Kramerville").await,
        )
        .with("opening_qty", 2)
        .with("opening_unit_cost_zar", "100.00")
        .create(owner)
        .await;
    let sku_id = chair["id"].as_str().unwrap().to_owned();
    owner
        .patch(
            &format!("/api/v1/skus/{sku_id}"),
            json!({"retail_inc_vat": "1150.00"}),
        )
        .await
        .expect(200);
    let order = json!({
        "company_id": app.team_id(),
        "channel": "storefront",
        "external_order_id": format!("order-{tag}-001"),
        "external_payment_id": format!("payment-{tag}-001"),
        "correlation_id": format!("storefront:order-{tag}-001"),
        "currency_code": "ZAR",
        "customer": {
            "external_id": format!("customer-{tag}-001"),
            "name": buyer,
            "email": format!("ada-storefront-{tag}@example.com"),
            "phone": "+27110000001",
            "billing_address": "1 Main Street, Johannesburg, 2000",
        },
        "fulfillment": {
            "type": "delivery",
            "reference": format!("delivery-{tag}-001"),
            "recipient": buyer,
            "address": {
                "address_1": "1 Main Street",
                "address_2": "Apt 2",
                "city": "Johannesburg",
                "province": "Gauteng",
                "postal_code": "2000",
                "country_code": "za",
            },
            "fee_ex_minor_zar": 0,
            "fee_vat_minor_zar": 0,
            "fee_total_minor_zar": 0,
        },
        "lines": [{
            "external_line_id": "line-1",
            "source_sku_id": sku_id,
            "sku": our_ref,
            "title": name,
            "quantity": 1,
            "unit_ex_minor_zar": 100000,
            "ex_minor_zar": 100000,
            "vat_minor_zar": 15000,
            "total_minor_zar": 115000,
        }],
        "totals": {
            "subtotal_ex_minor_zar": 100000,
            "tax_minor_zar": 15000,
            "delivery_ex_minor_zar": 0,
            "delivery_tax_minor_zar": 0,
            "delivery_total_minor_zar": 0,
            "total_minor_zar": 115000,
        },
        "payment": {
            "provider": "pp_paystack_checkout",
            "reference": format!("gateway-ref-{tag}-001"),
            "captured_at": "2026-09-28T18:00:00Z",
            "amount_minor_zar": 115000,
            "currency_code": "ZAR",
        },
    });
    (order, sku_id)
}

pub const PRODUCTS: &str = "/api/v1/ops-commerce/v1/products";
/// Where the shop sends paid orders.
pub const PAID_ORDERS: &str = "/api/v1/ops-commerce/v1/orders";
/// The same orders as the staff see them.
pub const HANDOFFS: &str = "/api/v1/storefront/orders";
pub const COMPANY_HEADER: &str = "X-Ops-Company-ID";

/// Python's `ops_headers`: the commerce service of the home business, with its token.
pub async fn shop(app: &TestApp, auto_publish: bool) -> Client {
    shop_with(app, |config| {
        config.ops_commerce_auto_publish_enabled = auto_publish;
    })
    .await
}

/// The commerce service under other settings as well. `change` may replace what `shop` sets.
pub async fn shop_with(app: &TestApp, change: impl FnOnce(&mut Config)) -> Client {
    let company = app.team_id().to_string();
    let shop = app.reconfigured(|config| {
        config.ops_commerce_company_id = company.clone();
        config.ops_commerce_token = TOKEN.into();
        config.ops_commerce_allowed_host = "test".into();
        change(config);
    });
    shop.await
        .with_bearer(TOKEN)
        .with_header(COMPANY_HEADER, &company)
}

/// The shop's product feed with these query parameters.
pub async fn feed(shop: &Client, query: &str) -> Value {
    shop.get(&format!("{PRODUCTS}{query}")).await.expect(200)
}

/// A colleague in the app `shop` talks to: staff routes for storefront orders answer 503
/// where the commerce service is not configured.
pub fn staff_of(app: &TestApp, shop: &Client, email: &str) -> Client {
    shop.clone()
        .without_header(COMPANY_HEADER)
        .with_bearer(&app.token_for(email).sign())
}

/// Python's `datetime.isoformat()` in UTC.
pub fn iso(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(SecondsFormat::Micros, false)
}

/// Offers three of a SKU to order for the next seven days, ready in 28 to 42 days. Returns
/// the promise a line ordered at `now` carries.
pub async fn offer_to_order(owner: &Client, sku_id: &str, now: DateTime<Utc>) -> Value {
    let terms = json!({
        "made_to_order_capacity": 3,
        "made_to_order_lead_time_min_days": 28,
        "made_to_order_lead_time_max_days": 42,
        "made_to_order_expires_at": iso(now + TimeDelta::days(7)),
    });
    let path = format!("/api/v1/skus/{sku_id}");
    let offer = owner.patch(&path, terms).await.expect(200);
    let day = |days: i64| (now + TimeDelta::days(days)).date_naive().to_string();
    json!({
        "kind": "made_to_order",
        "offer_id": offer["made_to_order_offer_id"],
        "min_lead_time_days": 28,
        "max_lead_time_days": 42,
        "estimated_from": day(28),
        "estimated_by": day(42),
        "expires_at": offer["made_to_order_expires_at"],
    })
}

/// The promise of a line that is in stock.
pub fn stocked_promise(now: DateTime<Utc>) -> Value {
    let today = now.date_naive().to_string();
    json!({"kind": "stocked", "estimated_from": today, "estimated_by": today})
}

/// The promise of a whole order whose latest line carries `line`.
pub fn order_promise(kind: &str, now: DateTime<Utc>, line: &Value) -> Value {
    json!({
        "version": 1,
        "kind": kind,
        "accepted_at": iso(now),
        "estimated_from": line["estimated_from"],
        "estimated_by": line["estimated_by"],
    })
}

/// `paid_order` for one stocked chair and one sofa made to order, R1 150.00 each. Returns
/// the order and the IDs of the chair and the sofa.
pub async fn mixed_order(
    app: &TestApp,
    owner: &Client,
    tag: &str,
    sofa_ref: &str,
    sofa_name: &str,
) -> (Value, String, String) {
    let (mut order, chair_id) = paid_order(app, owner, tag).await;
    let now = Utc::now();
    let sofa_id = made_to_order_sofa(owner, sofa_ref, sofa_name, "1150.00").await;
    let promise = offer_to_order(owner, &sofa_id, now).await;
    order["lines"][0]["fulfillment_promise"] = stocked_promise(now);
    order["fulfillment_promise"] = order_promise("mixed", now, &promise);
    order["lines"].as_array_mut().unwrap().push(json!({
        "external_line_id": "line-mto",
        "source_sku_id": sofa_id,
        "sku": sofa_ref,
        "title": sofa_name,
        "quantity": 1,
        "unit_ex_minor_zar": 100000,
        "ex_minor_zar": 100000,
        "vat_minor_zar": 15000,
        "total_minor_zar": 115000,
        "fulfillment_promise": promise,
    }));
    let totals = &mut order["totals"];
    totals["subtotal_ex_minor_zar"] = json!(200000);
    totals["tax_minor_zar"] = json!(30000);
    totals["total_minor_zar"] = json!(230000);
    order["payment"]["amount_minor_zar"] = json!(230000);
    (order, chair_id, sofa_id)
}

/// A linen sofa without stock at this price. Returns its ID.
pub async fn made_to_order_sofa(
    owner: &Client,
    our_ref: &str,
    name: &str,
    retail_inc_vat: &str,
) -> String {
    let sofa = sku(our_ref)
        .with("name", name)
        .with("design", name)
        .with("fabric", "Linen")
        .create(owner)
        .await;
    let sofa_id = sofa["id"].as_str().unwrap().to_owned();
    let price = json!({"retail_inc_vat": retail_inc_vat});
    let path = format!("/api/v1/skus/{sofa_id}");
    owner.patch(&path, price).await.expect(200);
    sofa_id
}

/// Puts a SKU on the shop, which no route does on its own.
pub fn publish(app: &TestApp, sku_id: &str) {
    let changed = app.sql(
        "UPDATE skus SET storefront_published = true WHERE id = $1::uuid",
        &[sku_id],
    );
    assert_eq!(changed, 1, "no SKU {sku_id}");
}

/// The rows of a table, whoever's they are. `table` comes from the test's own code.
pub fn count_rows(app: &TestApp, table: &str) -> i64 {
    let count = format!("SELECT to_jsonb(count(*)) AS value FROM {table}");
    app.value(&count, &[]).as_i64().unwrap()
}
