//! S5 SKU wholesale/retail VAT price tests.

use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        skus::{sku, sku_path},
        values::{dec, decimal},
    },
};

/// A new app, its owner and the path of an unpriced SKU.
async fn unpriced(suffix: &str) -> (TestApp, Client, String) {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let path = sku_path(&sku(&format!("VEL-PRICE-{suffix}")).create(&owner).await);
    (app, owner, path)
}

async fn set_vat_rate(owner: &Client, rate: &str) {
    let settings = owner.patch("/api/v1/settings", json!({"vat_rate": rate}));
    settings.await.expect(200);
}

#[actix_web::test]
async fn test_patch_wholesale_ex_vat_derives_inc() {
    let (_app, owner, path) = unpriced("WEX").await;
    let sku = owner.patch(&path, json!({"wholesale_ex_vat": "100.00"}));
    let sku = sku.await.expect(200);
    assert_eq!(sku["wholesale_ex_vat"], "100.00");
    assert_eq!(sku["wholesale_inc_vat"], "115.00");
}

#[actix_web::test]
async fn test_patch_retail_inc_vat_derives_ex() {
    let (_app, owner, path) = unpriced("RINC").await;
    let sku = owner.patch(&path, json!({"retail_inc_vat": "2300.00"}));
    let sku = sku.await.expect(200);
    assert_eq!(sku["retail_inc_vat"], "2300.00");
    assert_eq!(sku["retail_ex_vat"], "2000.00");
}

#[actix_web::test]
async fn test_exact_catalogue_retail_price_keeps_invoice_rounding() {
    for (vat_rate, gross, net, invoice_total) in [
        ("0.15", "999.00", "868.70", "999.01"),
        ("0.16", "3990.00", "3439.66", "3990.01"),
        ("0.1501", "2.95", "2.56", "2.94"),
    ] {
        let (_app, owner, path) = unpriced("EXACT-RETAIL").await;
        set_vat_rate(&owner, vat_rate).await;

        let initial = owner.patch(&path, json!({"retail_ex_vat": net})).await;
        assert_eq!(initial.expect(200)["retail_inc_vat"], invoice_total);

        let updated = owner.patch(&path, json!({"retail_inc_vat": gross})).await;
        let reloaded = owner.get(&path).await;
        for sku in [updated.expect(200), reloaded.expect(200)] {
            assert_eq!(sku["retail_inc_vat"], gross, "VAT {vat_rate}");
            assert_eq!(sku["retail_ex_vat"], net, "VAT {vat_rate}");
        }

        let invoice = owner
            .post(
                &format!("{path}/price-preview"),
                json!({"classification": "Retail", "quantity": 1}),
            )
            .await
            .expect(200);
        assert_eq!(invoice["unit_ex_vat"], net);
        assert_eq!(invoice["total_inc_vat"], invoice_total);
    }
}

#[actix_web::test]
async fn test_exact_retail_price_preview_accepts_the_existing_invoice_limit() {
    let (_app, owner, path) = unpriced("MAX-RETAIL").await;
    set_vat_rate(&owner, "0.75").await;

    let prices = json!({"retail_inc_vat": "17499999999.99"});
    let preview = owner
        .post(
            &format!("{path}/price-preview"),
            json!({"classification": "Retail", "quantity": 1, "price_changes": prices}),
        )
        .await
        .expect(200);
    assert_eq!(preview["unit_ex_vat"], "9999999999.99");
    let saved = owner.patch(&path, prices.clone()).await.expect(200);
    assert_eq!(saved["retail_inc_vat"], prices["retail_inc_vat"]);
}

#[actix_web::test]
async fn test_patch_preserves_rounding_for_legacy_sub_cent_retail_input() {
    let (_app, owner, path) = unpriced("SUB-CENT-RETAIL").await;
    let updated = owner.patch(&path, json!({"retail_inc_vat": "999.004"}));
    let updated = updated.await.expect(200);
    assert_eq!(updated["retail_inc_vat"], "999.01");
    assert_eq!(updated["retail_ex_vat"], "868.70");
}

#[actix_web::test]
async fn test_inc_to_ex_round_half_up() {
    let (_app, owner, path) = unpriced("ROUND").await;
    let sku = owner.patch(&path, json!({"retail_inc_vat": "2500.00"}));
    assert_eq!(sku.await.expect(200)["retail_ex_vat"], "2173.91");
}

#[actix_web::test]
async fn test_catalogue_prices_convert_at_the_team_rate() {
    let (_app, owner, path) = unpriced("VAT15").await;
    let sku = owner.patch(&path, json!({"wholesale_ex_vat": "100.00"}));
    assert_eq!(sku.await.expect(200)["wholesale_inc_vat"], "115.00");

    // ADR 0003: no hard-coded rate; the catalogue follows the team's setting today.
    set_vat_rate(&owner, "0.16").await;
    let sku = owner.patch(&path, json!({"retail_inc_vat": "1160.00"}));
    let sku = sku.await.expect(200);
    assert_eq!(sku["wholesale_inc_vat"], "116.00");
    assert_eq!(sku["retail_ex_vat"], "1000.00");
}

#[actix_web::test]
async fn test_patch_stockist_and_decorator_inc_vat() {
    let (_app, owner, path) = unpriced("TIERS").await;
    let sku = owner
        .patch(
            &path,
            json!({"stockist_inc_vat": "1150.00", "decorator_ex_vat": "450.00"}),
        )
        .await
        .expect(200);
    assert_eq!(sku["stockist_ex_vat"], "1000.00");
    assert_eq!(sku["stockist_inc_vat"], "1150.00");
    assert_eq!(sku["decorator_ex_vat"], "450.00");
    assert_eq!(sku["decorator_inc_vat"], "517.50");
    assert_eq!(sku["retail_ex_vat"], Value::Null);
    assert_eq!(sku["wholesale_ex_vat"], Value::Null);
}

#[actix_web::test]
async fn test_price_preview_uses_saved_stockist_and_prices_the_draft_per_line() {
    let (_app, owner, path) = unpriced("PREVIEW").await;
    let saved = owner.patch(&path, json!({"stockist_ex_vat": "2099.00"}));
    let saved = saved.await.expect(200);
    let preview_path = format!("{path}/price-preview");

    let preview = owner
        .post(
            &preview_path,
            json!({"classification": "Stockist", "quantity": 1}),
        )
        .await
        .expect(200);
    assert_eq!(decimal(&preview["vat_rate"]), dec("0.15"));
    assert_eq!(
        preview,
        json!({
            "vat_rate": preview["vat_rate"],
            "unit_ex_vat": "2099.00",
            "subtotal_ex_vat": "2099.00",
            "vat_amount": "314.85",
            "total_inc_vat": "2413.85",
            "source": "stockist",
        })
    );

    let draft = owner
        .post(
            &preview_path,
            json!({
                "classification": "Stockist",
                "quantity": 3,
                "price_changes": {"stockist_ex_vat": "0.03"},
            }),
        )
        .await
        .expect(200);
    assert_eq!(draft["subtotal_ex_vat"], "0.09");
    assert_eq!(draft["vat_amount"], "0.01");
    assert_eq!(draft["total_inc_vat"], "0.10");
    let reloaded = owner.get(&path).await.expect(200);
    assert_eq!(reloaded["stockist_ex_vat"], "2099.00");
    assert!(saved["updated_at"].is_string());
    assert_eq!(reloaded["updated_at"], saved["updated_at"]);
}

#[actix_web::test]
async fn test_price_preview_honours_clear_and_retail_conversion_at_the_team_rate() {
    let (_app, owner, path) = unpriced("PREVIEW-RETAIL").await;
    let prices = json!({"wholesale_ex_vat": "100.00", "retail_ex_vat": "250.00"});
    owner.patch(&path, prices).await.expect(200);
    set_vat_rate(&owner, "0.16").await;
    let preview_path = format!("{path}/price-preview");
    let updates = json!({"wholesale_ex_vat": null, "retail_inc_vat": "116.00"});

    let preview = owner
        .post(
            &preview_path,
            json!({"classification": "Wholesale", "quantity": 2, "price_changes": updates}),
        )
        .await
        .expect(200);
    assert_eq!(decimal(&preview["vat_rate"]), dec("0.16"));
    assert_eq!(preview["source"], "retail_fallback");
    assert_eq!(preview["unit_ex_vat"], "100.00");
    assert_eq!(preview["subtotal_ex_vat"], "200.00");
    assert_eq!(preview["vat_amount"], "32.00");
    assert_eq!(preview["total_inc_vat"], "232.00");
    let reloaded = owner.get(&path).await.expect(200);
    assert_eq!(reloaded["wholesale_ex_vat"], "100.00");
    assert_eq!(reloaded["retail_ex_vat"], "250.00");

    owner.patch(&path, updates).await.expect(200);
    let after_save = owner
        .post(
            &preview_path,
            json!({"classification": "Wholesale", "quantity": 2}),
        )
        .await
        .expect(200);
    assert_eq!(after_save, preview);
}

#[actix_web::test]
async fn test_price_preview_rejects_unavailable_or_invalid_amounts() {
    let (_app, owner, path) = unpriced("PREVIEW-INVALID").await;
    for (overrides, status) in [
        (json!({}), 400),
        (json!({"quantity": 0}), 422),
        (json!({"quantity": 1000}), 422),
        (json!({"quantity": 1.5}), 422),
        (json!({"price_changes": {"stockist_ex_vat": "-1.00"}}), 422),
        (json!({"price_changes": {"stockist_ex_vat": "1.001"}}), 422),
        (
            json!({"price_changes": {"stockist_inc_vat": "115.00"}}),
            422,
        ),
    ] {
        let mut request = json!({"classification": "Stockist", "quantity": 1});
        for (field, value) in overrides.as_object().unwrap() {
            request[field] = value.clone();
        }
        let preview = owner.post(&format!("{path}/price-preview"), request).await;
        assert_eq!(preview.status(), status, "{overrides}: {}", preview.text());
    }
}
