//! The shop's side of the storefront API.

use serde_json::{Value, json};

use super::skus::sku;
use crate::support::{Client, TestApp};

pub const PRODUCTS: &str = "/api/v1/ops-commerce/v1/products";

/// Python's `ops_headers`: the commerce service of the home business, with its token.
pub async fn shop(app: &TestApp, auto_publish: bool) -> Client {
    let company = app.team_id().to_string();
    let shop = app.reconfigured(|config| {
        config.ops_commerce_company_id = company.clone();
        config.ops_commerce_token = "storefront-test-token".into();
        config.ops_commerce_allowed_host = "test".into();
        config.ops_commerce_auto_publish_enabled = auto_publish;
    });
    shop.await
        .with_bearer("storefront-test-token")
        .with_header("X-Ops-Company-ID", &company)
}

/// The shop's product feed with these query parameters.
pub async fn feed(shop: &Client, query: &str) -> Value {
    shop.get(&format!("{PRODUCTS}{query}")).await.expect(200)
}

/// Python's `_paid_order_payload` for `fixture_tag`: a stocked SKU at R1150 and an order the
/// shop has been paid for. Returns the body and the SKU's ID.
pub async fn paid_order(app: &TestApp, owner: &Client, tag: &str) -> (Value, String) {
    let (our_ref, name) = (
        format!("STOREFRONT-CHAIR-{tag}"),
        format!("Storefront chair {tag}"),
    );
    let created = sku(&our_ref)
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
    let sku_id = created["id"].as_str().unwrap().to_owned();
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
            "name": format!("Ada Storefront {tag}"),
            "email": format!("ada-storefront-{tag}@example.com"),
            "phone": "+27110000001",
            "billing_address": "1 Main Street, Johannesburg, 2000",
        },
        "fulfillment": {
            "type": "delivery",
            "reference": format!("delivery-{tag}-001"),
            "recipient": format!("Ada Storefront {tag}"),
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
            "unit_ex_minor_zar": 100_000,
            "ex_minor_zar": 100_000,
            "vat_minor_zar": 15_000,
            "total_minor_zar": 115_000,
        }],
        "totals": {
            "subtotal_ex_minor_zar": 100_000,
            "tax_minor_zar": 15_000,
            "delivery_ex_minor_zar": 0,
            "delivery_tax_minor_zar": 0,
            "delivery_total_minor_zar": 0,
            "total_minor_zar": 115_000,
        },
        "payment": {
            "provider": "pp_paystack_checkout",
            "reference": format!("gateway-ref-{tag}-001"),
            "captured_at": "2026-09-28T18:00:00Z",
            "amount_minor_zar": 115_000,
            "currency_code": "ZAR",
        },
    });
    (order, sku_id)
}
