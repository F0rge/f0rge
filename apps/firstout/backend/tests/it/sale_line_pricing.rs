//! Sale line pricing at its interface (Firstout ADR 0001 and 0002), without HTTP, and the
//! draft reprice. The pure parts are tested beside their code in `src/domain`.

use firstout_backend::{
    application::{
        customers,
        sale_line_pricing::{PricingOptions, SaleLinePricing, authority_of},
    },
    domain::{
        customers::{Customer, NewCustomer, PriceClassification},
        error::{Kind, Result},
        sale_line_pricing::{PricingAuthority, SaleLineRequest, SalePricePreview, SavedLine},
        skus::Sku,
        suspect_price::RESTRICTED_SUSPECT_PRICE_WARNING,
    },
    infrastructure::db::{Tx, price_lists, skus},
};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    TestApp,
    factories::{
        customers::customer,
        skus::{insert_sku, priced_sku},
    },
};

const STAFF: PricingAuthority = PricingAuthority {
    can_discount: true,
    ..NOBODY
};

/// May change nothing and sees no cost. No cap.
pub const NOBODY: PricingAuthority = PricingAuthority {
    can_discount: false,
    can_exceed_cap: false,
    can_override: false,
    sees_cost: false,
    discount_cap: None,
};

fn d(value: &str) -> Decimal {
    value.parse().unwrap()
}

/// A SKU sold at `retail`, as the pricing reads it. `wholesale` may be missing.
pub fn sku(app: &TestApp, our_ref: &str, retail: &str, wholesale: Option<&str>) -> Sku {
    let id = insert_sku(app, our_ref);
    app.sql(
        "UPDATE skus SET retail_ex_vat = $2::numeric, wholesale_ex_vat = NULLIF($3, '')::numeric
         WHERE id = $1::uuid",
        &[&id.to_string(), retail, wholesale.unwrap_or_default()],
    );
    reload(app, id)
}

pub fn reload(app: &TestApp, id: Uuid) -> Sku {
    app.tx(|tx| {
        let team_id = tx.team_id()?;
        Ok(skus::by_id(tx, team_id, id)?)
    })
    .unwrap()
}

pub fn retail_customer(app: &TestApp) -> Customer {
    app.tx(|tx| customers::create(tx, &NewCustomer::named("Pricing customer")))
        .customer
}

/// A wholesale customer with a price list that prices one SKU.
fn listed_customer(app: &TestApp, list_name: &str, sku: &Sku, unit_ex_vat: &str) -> Customer {
    app.tx(|tx| {
        let now = tx.now();
        let list = price_lists::insert(tx, list_name, false, now)?;
        price_lists::insert_item(tx, list.id, sku.id, d(unit_ex_vat), now)?;
        let new = NewCustomer {
            price_classification: PriceClassification::Wholesale,
            price_list_id: Some(list.id),
            ..NewCustomer::named(format!("Customer of {list_name}"))
        };
        Ok(customers::create(tx, &new)?.customer)
    })
}

/// Runs the pricing as the home business. `enforce` as in Python.
pub fn price(
    app: &TestApp,
    customer: &Customer,
    lines: &[SaleLineRequest<'_>],
    authority: PricingAuthority,
    enforce: bool,
) -> Result<SalePricePreview> {
    price_at(app, customer, lines, authority, enforce, None)
}

fn price_at(
    app: &TestApp,
    customer: &Customer,
    lines: &[SaleLineRequest<'_>],
    authority: PricingAuthority,
    enforce: bool,
    vat_rate: Option<Decimal>,
) -> Result<SalePricePreview> {
    let options = PricingOptions {
        vat_rate,
        ..PricingOptions::default()
    };
    app.state().tx(Some(app.team_id()), |tx: &mut Tx<'_>| {
        let pricing = SaleLinePricing::for_customer(tx, customer, authority, options)?;
        if enforce {
            pricing.price(tx, lines)
        } else {
            pricing.preview(tx, lines)
        }
    })
}

pub fn saved(unit: &str, discount: &str, quantity: i32) -> SavedLine {
    SavedLine {
        quantity,
        unit_ex_vat: d(unit),
        discount_percent: d(discount),
        price_warning: None,
    }
}

/// ADR 0003: no hard-coded rate. The business's rate prices new documents; a stored
/// document's rate reprices that document whatever the setting says today.
#[actix_web::test]
async fn test_vat_comes_from_the_team_rate_or_the_stored_document_rate() {
    let app = TestApp::new().await;
    let sku = sku(&app, "SLP-RATE", "1000.00", None);
    let customer = retail_customer(&app);
    app.tx(|tx| firstout_backend::application::team_settings::get_or_create(tx));
    assert_eq!(app.sql("UPDATE team_settings SET vat_rate = 0.16", &[]), 1);

    let lines = [SaleLineRequest::of(&sku, 2)];
    let today = price(&app, &customer, &lines, STAFF, true).unwrap();
    let line = &today.lines[0];
    assert_eq!(today.vat_rate, d("0.16"));
    assert_eq!(
        (line.ex_vat, line.vat_amount, line.inc_vat),
        (d("2000.00"), d("320.00"), d("2320.00"))
    );
    assert_eq!(line.unit_inc_vat, d("1160.00"));
    assert_eq!(
        (
            today.vat_amount,
            today.total_inc_vat,
            today.before_discount_inc_vat
        ),
        (d("320.00"), d("2320.00"), d("2320.00"))
    );

    let stored = price_at(&app, &customer, &lines, STAFF, true, Some(d("0.15"))).unwrap();
    assert_eq!(stored.vat_rate, d("0.15"));
    assert_eq!(
        (stored.vat_amount, stored.total_inc_vat),
        (d("300.00"), d("2300.00"))
    );
    // The rate is part of the agreed calculation: a rate change is a price change.
    assert_ne!(stored.price_revision, today.price_revision);
}

#[actix_web::test]
async fn test_price_list_beats_tier_beats_retail_and_cin7_lists_are_skipped() {
    let app = TestApp::new().await;
    let tiered = sku(&app, "SLP-TIER", "100.00", Some("80.00"));
    let no_tier = sku(&app, "SLP-NOTIER", "100.00", None);
    let listed = listed_customer(&app, "Hand-made trade list", &tiered, "70.00");
    let cin7 = listed_customer(&app, "Cin7 Tier 7", &tiered, "50.00");
    let one = |customer: &Customer, sku: &Sku| {
        price(&app, customer, &[SaleLineRequest::of(sku, 1)], STAFF, true).unwrap()
    };

    let by_list = one(&listed, &tiered);
    assert_eq!(
        (by_list.lines[0].unit_ex_vat, by_list.lines[0].source),
        (d("70.00"), "price_list")
    );
    assert_eq!(
        by_list.price_list_name.as_deref(),
        Some("Hand-made trade list")
    );

    let missing = one(&listed, &no_tier).lines.remove(0);
    assert_eq!(
        (missing.unit_ex_vat, missing.source),
        (d("100.00"), "retail_fallback")
    );
    let warning = missing.price_warning.unwrap();
    assert!(warning.starts_with("No price in Hand-made trade list"));

    let by_tier = one(&cin7, &tiered).lines.remove(0);
    assert_eq!(
        (by_tier.unit_ex_vat, by_tier.source),
        (d("80.00"), "wholesale")
    );
    let retail = one(&retail_customer(&app), &tiered);
    assert_eq!(
        (retail.lines[0].unit_ex_vat, retail.lines[0].source),
        (d("100.00"), "retail")
    );
    assert!(retail.prices_include_vat);
}

#[actix_web::test]
async fn test_discount_authority() {
    let app = TestApp::new().await;
    let sku = sku(&app, "SLP-DISC", "100.00", None);
    let customer = retail_customer(&app);
    let authority = |can_discount, can_exceed_cap, cap: Option<&str>| PricingAuthority {
        can_discount,
        can_exceed_cap,
        discount_cap: cap.map(d),
        ..NOBODY
    };
    let nothing = authority(false, false, Some("10"));
    let kept = saved("100.00", "20", 1);
    for (authority, discount, saved, blocked) in [
        (nothing, "5", None, Some(("till.discount", Kind::Forbidden))),
        (authority(true, false, Some("10")), "10", None, None),
        (
            authority(true, false, Some("10")),
            "15",
            None,
            Some(("users.manage", Kind::Conflict)),
        ),
        (authority(true, true, Some("10")), "15", None, None),
        (authority(true, false, None), "60", None, None),
        // A discount the document already carries was authorised when it was given.
        (nothing, "20", Some(kept.clone()), None),
        (
            nothing,
            "25",
            Some(kept.clone()),
            Some(("till.discount", Kind::Forbidden)),
        ),
        // Removing a discount raises the price: no authority needed.
        (nothing, "0", Some(kept), None),
        // A kept discount on more units than were authorised needs the permission again.
        (
            nothing,
            "20",
            Some(saved("100.00", "20", 0)),
            Some(("till.discount", Kind::Forbidden)),
        ),
    ] {
        let case = format!("{authority:?} {discount} {saved:?}");
        let line = [SaleLineRequest {
            discount_percent: d(discount),
            saved,
            ..SaleLineRequest::of(&sku, 1)
        }];
        let preview = price(&app, &customer, &line, authority, false).unwrap();
        assert_eq!(
            preview.lines[0].blocked_by,
            blocked.map(|(key, _)| key),
            "{case}"
        );
        let enforced = price(&app, &customer, &line, authority, true);
        match blocked {
            // A refused discount is left out of the amounts.
            Some((_, kind)) => {
                assert_eq!(
                    (preview.lines[0].discount_percent, preview.subtotal_ex_vat),
                    (d("0"), d("100")),
                    "{case}"
                );
                assert!(enforced.unwrap_err().is(kind), "{case}");
            }
            None => assert_eq!(
                enforced.unwrap().subtotal_ex_vat,
                d("100") - d(discount),
                "{case}"
            ),
        }
    }
}

#[actix_web::test]
async fn test_price_override_needs_its_own_permission() {
    let app = TestApp::new().await;
    let sku = sku(&app, "SLP-OVER", "100.00", None);
    let customer = retail_customer(&app);
    let capped = PricingAuthority {
        discount_cap: Some(d("10")),
        ..NOBODY
    };
    let discounts = PricingAuthority {
        can_discount: true,
        ..capped
    };
    let overrides = PricingAuthority {
        can_override: true,
        ..capped
    };
    let asked = |quantity, unit| SaleLineRequest {
        unit_ex_vat: Some(d(unit)),
        ..SaleLineRequest::of(&sku, quantity)
    };
    let override_ = [asked(2, "90.00")];

    let refused = price(&app, &customer, &override_, discounts, false).unwrap();
    assert_eq!(refused.lines[0].blocked_by, Some("sales.price_override"));
    let refusal = price(&app, &customer, &override_, discounts, true).unwrap_err();
    assert!(refusal.is(Kind::Forbidden));
    assert!(refusal.to_string().contains("sales.price_override"));

    let allowed = price(&app, &customer, &override_, overrides, true).unwrap();
    let allowed = &allowed.lines[0];
    assert_eq!(
        (allowed.unit_ex_vat, allowed.resolved_unit_ex_vat),
        (d("90.00"), Some(d("100.00")))
    );
    assert_eq!((allowed.source, allowed.ex_vat), ("override", d("180.00")));

    // Sending the resolved price, or the price the document already holds, is no override.
    let kept = SaleLineRequest {
        saved: Some(saved("90.00", "0", 1)),
        ..asked(1, "90.00")
    };
    let priced = price(&app, &customer, &[asked(1, "100.00"), kept], capped, true).unwrap();
    let sources: Vec<&str> = priced.lines.iter().map(|line| line.source).collect();
    assert_eq!(sources, ["retail", "saved"]);
}

#[actix_web::test]
async fn test_free_text_line_charges_its_unit() {
    let app = TestApp::new().await;
    let customer = retail_customer(&app);
    let lines = [SaleLineRequest::free_text(3, d("33.33"))];
    let priced = price(&app, &customer, &lines, STAFF, true).unwrap();
    let line = &priced.lines[0];
    assert_eq!(
        (line.sku_id, line.source, line.resolved_unit_ex_vat),
        (None, "manual", None)
    );
    assert_eq!(
        (
            priced.subtotal_ex_vat,
            priced.vat_amount,
            priced.total_inc_vat
        ),
        (d("99.99"), d("15.00"), d("114.99"))
    );
}

#[actix_web::test]
async fn test_suspect_price_warning_follows_the_viewer() {
    let app = TestApp::new().await;
    let placeholder = sku(&app, "SLP-R1", "1.00", None);
    let fine = sku(&app, "SLP-FINE", "500.00", None);
    let customer = retail_customer(&app);
    let lines = [
        SaleLineRequest::of(&placeholder, 1),
        SaleLineRequest::of(&fine, 1),
    ];

    let hidden = price(&app, &customer, &lines, STAFF, true).unwrap();
    let warnings: Vec<Option<&str>> = hidden
        .lines
        .iter()
        .map(|line| line.suspect_price_warning.as_deref())
        .collect();
    assert_eq!(warnings, [Some(RESTRICTED_SUSPECT_PRICE_WARNING), None]);
    let sees_cost = PricingAuthority {
        sees_cost: true,
        ..NOBODY
    };
    let shown = price(&app, &customer, &lines, sees_cost, true).unwrap();
    let warning = shown.lines[0].suspect_price_warning.as_deref().unwrap();
    assert!(warning.contains("R1.15 incl. VAT (R1.00 excl.)"));
    // The till's price revision ignores viewer-only warnings.
    assert_eq!(hidden.price_revision, shown.price_revision);
}

#[actix_web::test]
async fn test_saved_override_is_kept_only_up_to_the_saved_quantity() {
    let app = TestApp::new().await;
    let sku = sku(&app, "SLP-KEPT", "100.00", None);
    let customer = retail_customer(&app);
    let line = |quantity, unit: Option<&str>| SaleLineRequest {
        unit_ex_vat: unit.map(d),
        saved: Some(saved("60.00", "0", 2)),
        ..SaleLineRequest::of(&sku, quantity)
    };
    let first = |lines: &[SaleLineRequest<'_>]| {
        let priced = price(&app, &customer, lines, STAFF, true).unwrap();
        (priced.lines[0].unit_ex_vat, priced.lines[0].source)
    };

    assert_eq!(first(&[line(2, None)]), (d("60.00"), "saved"));
    // More units: an omitted unit takes today's price; asking for the old one is an override.
    assert_eq!(first(&[line(3, None)]), (d("100.00"), "retail"));
    let asked = [line(3, Some("60.00"))];
    let refused = price(&app, &customer, &asked, NOBODY, false).unwrap();
    assert_eq!(refused.lines[0].blocked_by, Some("sales.price_override"));
    // A refused override is priced at the resolved unit.
    assert_eq!(
        (refused.lines[0].unit_ex_vat, refused.subtotal_ex_vat),
        (d("100.00"), d("300.00"))
    );
    let refusal = price(&app, &customer, &asked, NOBODY, true).unwrap_err();
    assert!(refusal.is(Kind::Forbidden));
}

/// A portal order (no user) may not discount or override; only `system()` may.
#[actix_web::test]
async fn test_no_staff_member_means_no_authority() {
    let app = TestApp::new().await;
    let sku = sku(&app, "SLP-NOBODY", "100.00", None);
    let customer = retail_customer(&app);
    let nobody = app.tx(|tx| authority_of(tx, None));
    assert!(!nobody.can_discount && !nobody.can_override && !nobody.can_exceed_cap);
    assert!(!nobody.sees_cost);
    for line in [
        SaleLineRequest {
            discount_percent: d("5"),
            ..SaleLineRequest::of(&sku, 1)
        },
        SaleLineRequest {
            unit_ex_vat: Some(d("50.00")),
            ..SaleLineRequest::of(&sku, 1)
        },
    ] {
        let line = [line];
        let refusal = price(&app, &customer, &line, nobody, true).unwrap_err();
        assert!(refusal.is(Kind::Forbidden));
        let allowed = price(&app, &customer, &line, PricingAuthority::system(), true).unwrap();
        assert_eq!(allowed.lines[0].blocked_by, None);
    }
}

/// Not in Python: a colleague's permissions and the business's cap reach the authority.
#[actix_web::test]
async fn a_colleagues_permissions_and_the_cap_make_their_authority() {
    let app = TestApp::new().await;
    app.tx(|tx| firstout_backend::application::team_settings::get_or_create(tx));
    app.sql(
        "UPDATE team_settings SET max_till_discount_percent = 12.5",
        &[],
    );
    let till = app.create_staff("pricing-till@example.com", "till");
    let authority = app.tx(|tx| authority_of(tx, Some(till)));
    let expected = PricingAuthority {
        can_discount: true,
        discount_cap: Some(d("12.5")),
        ..NOBODY
    };
    assert_eq!(authority, expected);
}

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
