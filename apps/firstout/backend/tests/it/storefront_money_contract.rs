//! Units of a line may share a cent that does not divide. Python validates the order line
//! model itself. It is the body of `POST /orders`, whose canonical form is hashed and kept in
//! `ops_commerce_orders.payload`, so both sides show over HTTP.

use serde_json::{Value, json};

use crate::support::{
    Client, Response, TestApp,
    factories::storefront::{PAID_ORDERS, count_rows, paid_order, shop},
};

struct Checkout {
    app: TestApp,
    shop: Client,
    order: Value,
}

impl Checkout {
    async fn new() -> Self {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let (order, _) = paid_order(&app, &owner, "rounded").await;
        Self {
            shop: shop(&app, false).await,
            app,
            order,
        }
    }

    /// Python's `line_payload`, for the one line of the order.
    fn line(&self) -> Value {
        json!({
            "external_line_id": "line-rounded",
            "source_sku_id": self.order["lines"][0]["source_sku_id"],
            "sku": self.order["lines"][0]["sku"],
            "title": "Rounded chair",
            "quantity": 2,
            "unit_ex_minor_zar": 86956,
            "unit_ex_remainder_minor_zar": 1,
            "ex_minor_zar": 173913,
            "vat_minor_zar": 26087,
            "total_minor_zar": 200000,
        })
    }

    /// Pays for exactly this line, so that only the line itself can be refused.
    async fn pay(&self, line: &Value) -> Response {
        let mut order = self.order.clone();
        order["lines"] = json!([line]);
        order["totals"]["subtotal_ex_minor_zar"] = line["ex_minor_zar"].clone();
        order["totals"]["tax_minor_zar"] = line["vat_minor_zar"].clone();
        order["totals"]["total_minor_zar"] = line["total_minor_zar"].clone();
        order["payment"]["amount_minor_zar"] = line["total_minor_zar"].clone();
        self.shop.post(PAID_ORDERS, order).await
    }

    /// The line as it was accepted.
    fn kept(&self) -> Value {
        self.app.value(
            "SELECT payload->'lines'->0 AS value FROM ops_commerce_orders",
            &[],
        )
    }
}

#[actix_web::test]
async fn test_allocated_unit_cents_validate_without_changing_line_identity_or_total() {
    let checkout = Checkout::new().await;
    checkout.pay(&checkout.line()).await.expect(201);
    let line = checkout.kept();
    assert_eq!(line["external_line_id"], "line-rounded");
    assert_eq!(line["unit_ex_remainder_minor_zar"], 1);
    let minor = |field: &str| line[field].as_i64().unwrap();
    assert_eq!(
        minor("ex_minor_zar") + minor("vat_minor_zar"),
        minor("total_minor_zar")
    );
}

#[actix_web::test]
async fn test_invalid_unit_cent_allocations_are_rejected() {
    let checkout = Checkout::new().await;
    for remainder in [-1, 2, 3] {
        let mut line = checkout.line();
        line["unit_ex_remainder_minor_zar"] = json!(remainder);
        let refused = checkout.pay(&line).await.expect(422);
        let faults = refused["detail"].as_array().unwrap();
        assert_eq!(faults.len(), 1, "{remainder}: {refused}");
        // The line is refused for its remainder, not the order for its totals.
        if remainder < 0 {
            let field = json!(["body", "lines", 0, "unit_ex_remainder_minor_zar"]);
            assert_eq!(faults[0]["loc"], field);
        } else {
            assert_eq!(faults[0]["loc"], json!(["body", "lines", 0]));
            assert_eq!(
                faults[0]["msg"],
                "Value error, order line unit rounding remainder exceeds its quantity"
            );
        }
    }
    assert_eq!(count_rows(&checkout.app, "ops_commerce_orders"), 0);
}

#[actix_web::test]
async fn test_legacy_exact_unit_payload_keeps_its_canonical_serialized_shape() {
    let checkout = Checkout::new().await;
    let mut payload = checkout.line();
    payload["unit_ex_minor_zar"] = json!(100000);
    payload["ex_minor_zar"] = json!(200000);
    payload["vat_minor_zar"] = json!(30000);
    payload["total_minor_zar"] = json!(230000);
    let fields = payload.as_object_mut().unwrap();
    fields.remove("unit_ex_remainder_minor_zar");
    checkout.pay(&payload).await.expect(201);
    let serialized = checkout.kept();
    assert_eq!(serialized.get("unit_ex_remainder_minor_zar"), None);
    payload["fulfillment_promise"] = Value::Null;
    assert_eq!(serialized, payload);
}

#[actix_web::test]
async fn nested_paid_snapshot_refusals_keep_the_legacy_error_locations() {
    let checkout = Checkout::new().await;
    let mut invalid_fee = checkout.order.clone();
    invalid_fee["fulfillment"]["fee_total_minor_zar"] = json!(1);
    let mut invalid_line = checkout.order.clone();
    invalid_line["lines"][0]["fulfillment_promise"] = json!({
        "kind": "made_to_order",
        "estimated_from": "2027-01-03",
        "estimated_by": "2027-01-04",
    });
    let mut invalid_window = checkout.order.clone();
    invalid_window["fulfillment_promise"] = json!({
        "version": 1,
        "kind": "stocked",
        "accepted_at": "2026-12-01T10:00:00Z",
        "estimated_from": "2027-01-04",
        "estimated_by": "2027-01-03",
    });
    for (body, location, message) in [
        (
            invalid_fee,
            json!(["body", "fulfillment"]),
            "delivery fee components do not balance",
        ),
        (
            invalid_line,
            json!(["body", "lines", 0, "fulfillment_promise"]),
            "made-to-order promise requires its offer and lead-time range",
        ),
        (
            invalid_window,
            json!(["body", "fulfillment_promise"]),
            "promise end date precedes its start date",
        ),
    ] {
        let response = checkout.shop.post(PAID_ORDERS, body).await.expect(422);
        let details = response["detail"].as_array().unwrap();
        assert_eq!(details.len(), 1);
        assert_eq!(details[0]["loc"], location);
        assert_eq!(details[0]["type"], "value_error");
        assert_eq!(details[0]["msg"], format!("Value error, {message}"));
    }
    assert_eq!(
        checkout.app.value(
            "SELECT to_jsonb(count(*)) AS value FROM ops_commerce_orders",
            &[]
        ),
        0,
    );
}

#[actix_web::test]
async fn paid_order_promise_version_normalizes_numeric_and_boolean_literal() {
    let checkout = Checkout::new().await;
    let mut order = checkout.order.clone();
    order["lines"][0]["fulfillment_promise"] = json!({
        "kind": "stocked", "estimated_from": "2027-01-03", "estimated_by": "2027-01-04",
    });
    order["fulfillment_promise"] = json!({
        "version": true, "kind": "stocked", "accepted_at": "2026-12-01T10:00:00Z",
        "estimated_from": "2027-01-03", "estimated_by": "2027-01-04",
    });
    let accepted = checkout
        .shop
        .post(PAID_ORDERS, order.clone())
        .await
        .expect(201);
    assert_eq!(accepted["fulfillment_promise"]["version"], 1);
    for version in [json!(1), json!(1.0)] {
        order["fulfillment_promise"]["version"] = version;
        assert_eq!(
            checkout
                .shop
                .post(PAID_ORDERS, order.clone())
                .await
                .expect(200),
            accepted
        );
    }
    order["fulfillment_promise"]["version"] = json!("1");
    let refused = checkout.shop.post(PAID_ORDERS, order).await.expect(422);
    let issue = &refused["detail"][0];
    assert_eq!(
        issue["loc"],
        json!(["body", "fulfillment_promise", "version"])
    );
    assert_eq!(issue["type"], "literal_error");
    assert_eq!(issue["msg"], "Input should be 1");
    assert_eq!(issue["ctx"]["expected"], "1");
}
