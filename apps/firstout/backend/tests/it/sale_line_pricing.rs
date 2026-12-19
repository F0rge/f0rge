//! Sale line pricing where a route shows it. The rule itself is tested beside its code: see
//! the `unit` rows of `LEDGER.csv`.

use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    TestApp,
    factories::{customers::customer, skus::priced_sku},
};

/// A draft order line stored before discounts were kept (NULL) has a net unit.
#[actix_web::test]
async fn test_draft_reprice_keeps_legacy_net_order_lines() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let legacy = priced_sku(&owner, "SLP-LEGACY", "100.00").await;
    let current = priced_sku(&owner, "SLP-CURRENT", "100.00").await;
    let id = |sku: &Value| sku["id"].as_str().unwrap().to_owned();
    let (legacy, current) = (id(&legacy), id(&current));
    let customer_id = customer("Pricing legacy")
        .with("price_classification", "Retail")
        .create_id(&owner)
        .await;
    let order_id = Uuid::new_v4().to_string();
    app.sql(
        "INSERT INTO sales_orders (id, so_number, customer_id, hold_stock, awaiting_stock, status,
             subtotal_ex_vat, vat_amount, total_inc_vat, vat_rate, amount_paid, prices_include_vat,
             created_at, updated_at)
         VALUES ($1::uuid, 'SO-TLEGACY', $2::uuid, false, false, 'draft',
             130.00, 19.50, 149.50, 0.15, 0, true, now(), now())",
        &[&order_id, &customer_id],
    );
    app.sql(
        "INSERT INTO sales_order_lines (id, sales_order_id, sku_id, qty, unit_ex_vat,
             discount_percent, description, held_qty, created_at, updated_at)
         VALUES (gen_random_uuid(), $1::uuid, $2::uuid, 1, 50.00, NULL, 'L', 0, now(), now()),
                (gen_random_uuid(), $1::uuid, $3::uuid, 1, 80.00, 0, 'N', 0, now(), now())",
        &[&order_id, &legacy, &current],
    );

    // Python calls `DraftRepriceService.reprice`, which is all this route does.
    owner
        .post(
            &format!("/api/v1/customers/{customer_id}/reprice-drafts"),
            Value::Null,
        )
        .await
        .expect(200);

    let units = app.value(
        "SELECT jsonb_object_agg(sku_id, unit_ex_vat::text) AS value
         FROM sales_order_lines WHERE sales_order_id = $1::uuid",
        &[&order_id],
    );
    assert_eq!(units, json!({&legacy: "50.00", &current: "100.00"}));
    let totals = app.value(
        "SELECT jsonb_build_array(subtotal_ex_vat::text, total_inc_vat::text) AS value
         FROM sales_orders WHERE id = $1::uuid",
        &[&order_id],
    );
    assert_eq!(totals, json!(["150.00", "172.50"]));
}
