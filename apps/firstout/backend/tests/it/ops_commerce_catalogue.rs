//! The versioned catalogue contract is the seam consumed by commerce adapters. The commerce
//! service refuses unknown keys: what is absent matters as much as what is there.

use std::collections::{BTreeMap, BTreeSet};

use actix_web::http::Method;
use chrono::{TimeDelta, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, OWNER_EMAIL, TestApp,
    factories::{
        catalogue::ensure_category,
        rows::insert,
        skus::{set_sell_rule, sku},
        storefront::{COMPANY_HEADER, PRODUCTS, feed, iso, publish, shop, shop_with, staff_of},
        values::text,
    },
};

/// 1x1 PNG; the upload route resizes it to the stored JPEG.
pub(super) const TINY_PNG: &[u8] =
    b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\
\x08\x02\x00\x00\x00\x90wS\xde\x00\x00\x00\x0cIDATx\x9cc\x00\x01\
\x00\x00\x05\x00\x01\r\n-\xb4\x00\x00\x00\x00IEND\xaeB`\x82";

const OTHER_COMPANY: &str = "00000000-0000-0000-0000-000000000001";

/// The products by SKU code.
async fn products(shop: &Client, query: &str) -> BTreeMap<String, Value> {
    let mut answer = feed(shop, query).await;
    let rows = answer["products"].take();
    let rows = rows.as_array().unwrap().iter();
    rows.map(|row| (text(&row["sku"]).to_owned(), row.clone()))
        .collect()
}

/// The one product of the feed.
async fn only_product(shop: &Client) -> Value {
    let answer = feed(shop, "").await;
    assert_eq!(answer["products"].as_array().unwrap().len(), 1, "{answer}");
    answer["products"][0].clone()
}

fn keys(row: &Value) -> BTreeSet<&str> {
    let row = row.as_object().unwrap();
    row.keys().map(String::as_str).collect()
}

/// One field of every product, by SKU code.
fn field<'a>(products: &'a BTreeMap<String, Value>, name: &str) -> BTreeMap<&'a str, &'a str> {
    products
        .iter()
        .map(|(code, row)| (code.as_str(), text(&row[name])))
        .collect()
}

#[actix_web::test]
async fn test_published_sku_is_scoped_and_does_not_leak_operational_fields() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let shop = shop(&app, false).await;
    let company_id = app.team_id().to_string();
    let created = sku("OPS-SOFA-001")
        .with("our_barcode", "OPS-SOFA-BAR")
        .with("name", "Arc sofa")
        .with("design", "Arc")
        .with("fabric", "Sand linen")
        .opening(&app.location_id(&owner, "Kramerville").await, 2)
        .with("opening_unit_cost_zar", "3000.00")
        .create(&owner)
        .await;
    let sku_id = text(&created["id"]);
    let path = format!("/api/v1/skus/{sku_id}");
    let edit = |change: Value| owner.patch(&path, change);
    edit(json!({"retail_inc_vat": "49990.00"}))
        .await
        .expect(200);

    assert_eq!(feed(&shop, "").await["products"], json!([]));
    publish(&app, sku_id);

    let payload = feed(&shop, "").await;
    assert_eq!(payload["company_id"], company_id);
    assert_eq!(payload["products"].as_array().unwrap().len(), 1);
    let product = &payload["products"][0];
    assert_eq!(product["source_sku_id"], sku_id);
    assert_eq!(product["sku"], "OPS-SOFA-001");
    assert_eq!(product["name"], "Arc sofa");
    assert_eq!(product["price_minor_zar"], 4999000);
    assert_eq!(product["available_quantity"], 2);
    assert!(text(&product["revision"]).ends_with('Z'));
    assert!(!text(&product["observed_at"]).is_empty());
    assert!(Uuid::parse_str(text(&product["source_sku_id"])).is_ok());
    let contract = BTreeSet::from([
        "source_sku_id",
        "sku",
        "name",
        "price_minor_zar",
        "available_quantity",
        "revision",
        "observed_at",
        "product_group_id",
        "product_title",
        "options",
        "acknowledged_commitment_ids",
        "made_to_order_offer",
    ]);
    assert_eq!(keys(product), contract);
    // Off by default the key is absent, not null: older strict storefront contracts reject it.
    let with_tokens = shop_with(&app, |c| c.ops_commerce_photo_tokens_enabled = true).await;
    let enabled = only_product(&with_tokens).await;
    let mut with_token = contract.clone();
    with_token.insert("photo_token");
    assert_eq!(keys(&enabled), with_token);
    assert_eq!(enabled["photo_token"], Value::Null);
    assert_eq!(product["acknowledged_commitment_ids"], json!([]));
    assert_eq!(product["product_group_id"], Value::Null);
    assert_eq!(product["product_title"], Value::Null);
    assert_eq!(product["options"], json!({}));
    assert_eq!(product["made_to_order_offer"], Value::Null);

    // A finite lead-time offer is operator-controlled and does not change physical stock.
    // Python reads the feed with photo tokens on from here; the offer does not depend on it.
    let offer = edit(json!({
        "made_to_order_capacity": 3,
        "made_to_order_lead_time_min_days": 28,
        "made_to_order_lead_time_max_days": 42,
        "made_to_order_expires_at": iso(Utc::now() + TimeDelta::days(45)),
    }));
    let offer = offer.await.expect(200);
    let first_offer_id = text(&offer["made_to_order_offer_id"]);
    assert!(!first_offer_id.is_empty());
    let configured = only_product(&with_tokens).await;
    assert_eq!(
        configured["made_to_order_offer"],
        json!({
            "id": first_offer_id,
            "capacity": 3,
            "min_lead_time_days": 28,
            "max_lead_time_days": 42,
            "expires_at": offer["made_to_order_expires_at"],
        })
    );
    assert_eq!(configured["available_quantity"], 2);
    let range_edit = edit(json!({
        "made_to_order_lead_time_min_days": 30,
        "made_to_order_lead_time_max_days": 45,
    }));
    let range_edit = range_edit.await.expect(200);
    assert_eq!(range_edit["made_to_order_offer_id"], first_offer_id);
    let new_allocation = edit(json!({"made_to_order_capacity": 4})).await.expect(200);
    assert_ne!(new_allocation["made_to_order_offer_id"], first_offer_id);
    let invalid_range = edit(json!({
        "made_to_order_lead_time_min_days": 50,
        "made_to_order_lead_time_max_days": 40,
    }));
    assert_eq!(invalid_range.await.status(), 400);
    let expired = json!({"made_to_order_expires_at": iso(Utc::now() - TimeDelta::seconds(1))});
    assert_eq!(edit(expired).await.status(), 400);
    let disabled = edit(json!({
        "made_to_order_capacity": null,
        "made_to_order_lead_time_min_days": null,
        "made_to_order_lead_time_max_days": null,
        "made_to_order_expires_at": null,
    }));
    disabled.await.expect(200);
    let without_offer = only_product(&with_tokens).await;
    assert_eq!(without_offer["made_to_order_offer"], Value::Null);

    let no_machine_auth = staff_of(&app, &shop, OWNER_EMAIL).get(PRODUCTS).await;
    assert_eq!(no_machine_auth.status(), 401);
    let wrong_token = shop.clone().with_bearer("other-token");
    assert_eq!(wrong_token.get(PRODUCTS).await.status(), 401);
    let wrong_company = shop.clone().with_header(COMPANY_HEADER, OTHER_COMPANY);
    assert_eq!(wrong_company.get(PRODUCTS).await.status(), 403);
    let wrong_host = shop.clone().with_header("host", "other-instance.example");
    assert_eq!(wrong_host.get(PRODUCTS).await.status(), 403);
    let unbound = shop_with(&app, |c| c.ops_commerce_allowed_host = String::new()).await;
    assert_eq!(unbound.get(PRODUCTS).await.status(), 503);

    edit(json!({"retail_inc_vat": "12000.00"}))
        .await
        .expect(200);
    let newer = only_product(&with_tokens).await;
    assert_eq!(newer["price_minor_zar"], 1200000);
    assert!(text(&newer["revision"]) > text(&product["revision"]));

    // A future importer writes the stock movement and acknowledgement atomically.
    // The snapshot reports the resulting physical stock without subtracting it again.
    let acknowledged_at = iso(Utc::now() + TimeDelta::seconds(1)).replace("+00:00", "");
    app.sql(
        "UPDATE location_stock SET on_hand = 1, updated_at = $2::timestamp WHERE sku_id = $1::uuid",
        &[sku_id, &acknowledged_at],
    );
    insert(
        &app,
        "ops_commerce_acknowledgements",
        json!({
            "commitment_id": "channel:order-1:line-1",
            "source_sku_id": sku_id,
            "quantity": 1,
            "updated_at": acknowledged_at,
        }),
    );
    let acknowledged = only_product(&with_tokens).await;
    assert_eq!(acknowledged["available_quantity"], 1);
    assert_eq!(
        acknowledged["acknowledged_commitment_ids"],
        json!(["channel:order-1:line-1"])
    );
    assert!(text(&acknowledged["revision"]) > text(&newer["revision"]));
}

#[actix_web::test]
async fn test_machine_photo_route_serves_only_published_photos_and_token_tracks_the_photo() {
    machine_photo_contract("sku.png", "image/png", TINY_PNG).await;
}

#[actix_web::test]
async fn valid_staff_upload_matches_machine_photo_contract() {
    let photo = crate::support::factories::photos::jpeg(8, 8, 80);
    machine_photo_contract("sku.jpg", "image/jpeg", &photo).await;
}

async fn machine_photo_contract(filename: &str, media_type: &str, bytes: &[u8]) {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let shop = shop_with(&app, |c| c.ops_commerce_photo_tokens_enabled = true).await;
    let created = sku("OPS-PHOTO-001")
        .with("our_barcode", "OPS-PHOTO-BAR")
        .with("name", "Arc sofa")
        .with("design", "Arc")
        .with("fabric", "Sand linen")
        .create(&owner)
        .await;
    let sku_id = text(&created["id"]);
    let path = format!("/api/v1/skus/{sku_id}");
    let price = json!({"retail_inc_vat": "11500.00"});
    owner.patch(&path, price).await.expect(200);
    let photo_route = format!("{PRODUCTS}/{sku_id}/photo");

    // Unpublished with no photo, then unpublished with a photo: both are not found.
    assert_eq!(shop.get(&photo_route).await.status(), 404);
    let upload = owner.request(Method::POST, &format!("{path}/photo"));
    let files = [("photo", filename, media_type, bytes)];
    assert_eq!(upload.multipart(&[], &files).send().await.status(), 200);
    assert_eq!(shop.get(&photo_route).await.status(), 404);
    publish(&app, sku_id);

    let served = shop.get(&photo_route).await;
    assert_eq!(served.status(), 200);
    assert_eq!(served.header("content-type"), Some("image/jpeg"));
    assert_eq!(served.header("cache-control"), Some("no-store"));
    assert_eq!(served.bytes()[..3], *b"\xff\xd8\xff");
    let staff_copy = owner.get(&format!("{path}/photo")).await;
    assert_eq!(served.bytes(), staff_copy.bytes());

    let refused = async |caller: Client| caller.get(&photo_route).await.status();
    assert_eq!(refused(staff_of(&app, &shop, OWNER_EMAIL)).await, 401);
    assert_eq!(refused(shop.clone().with_bearer("other")).await, 401);
    let other = shop.clone().with_header(COMPANY_HEADER, OTHER_COMPANY);
    assert_eq!(refused(other).await, 403);
    let elsewhere = shop.clone().with_header("host", "other-instance.example");
    assert_eq!(refused(elsewhere).await, 403);
    let unknown = format!("{PRODUCTS}/00000000-0000-0000-0000-000000000007/photo");
    assert_eq!(shop.get(&unknown).await.status(), 404);

    let first = only_product(&shop).await;
    assert_eq!(text(&first["photo_token"]).len(), 64);
    // A price edit moves the revision but not the photo token.
    let price = json!({"retail_inc_vat": "12000.00"});
    owner.patch(&path, price).await.expect(200);
    let second = only_product(&shop).await;
    assert!(text(&second["revision"]) > text(&first["revision"]));
    assert_eq!(second["photo_token"], first["photo_token"]);

    // A photo stored under another key is a different photo.
    app.sql(
        "UPDATE skus SET photo_storage_key = photo_storage_key || '.v2' WHERE id = $1::uuid",
        &[sku_id],
    );
    let third = only_product(&shop).await;
    assert_ne!(third["photo_token"], Value::Null);
    assert_ne!(third["photo_token"], first["photo_token"]);

    app.sql(
        "UPDATE skus SET storefront_published = false WHERE id = $1::uuid",
        &[sku_id],
    );
    assert_eq!(shop.get(&photo_route).await.status(), 404);
}

#[actix_web::test]
async fn test_service_credential_cannot_select_another_database_backed_instance() {
    let first_company = TestApp::new().await.team_id().to_string();
    let second = TestApp::new().await;
    let other_company = second.add_team("other-operational-instance").to_string();
    let instance = shop_with(&second, |config| {
        config.ops_commerce_company_id = other_company.clone();
        config.ops_commerce_token = "second-instance-token".into();
        config.ops_commerce_allowed_host = "other-instance.test".into();
    });
    let caller = instance.await.with_header("host", "other-instance.test");
    let with = |token: &str, company: &str| {
        let caller = caller.clone().with_bearer(token);
        caller.with_header(COMPANY_HEADER, company)
    };
    let first_token = with("first-instance-token", &first_company);
    assert_eq!(first_token.get(PRODUCTS).await.status(), 401);
    let wrong_company = with("second-instance-token", &first_company);
    assert_eq!(wrong_company.get(PRODUCTS).await.status(), 403);
    let correct = with("second-instance-token", &other_company);
    assert_eq!(
        feed(&correct, "").await,
        json!({"company_id": other_company, "products": []})
    );
}

/// Python's `sku` and `_shop_sku`: a priced SKU with a photo, unless `fields` say otherwise.
fn shop_sku(app: &TestApp, our_ref: &str, category: Option<&str>, fields: Value) -> String {
    let mut row = json!({
        "our_ref": our_ref,
        "our_barcode": our_ref,
        "name": format!("{our_ref} name"),
        "design": our_ref,
        "fabric": "plain",
        "retail_ex_vat": 1000,
        "category": category,
        "photo_storage_key": format!("photos/{our_ref}.jpg"),
    });
    for (name, value) in fields.as_object().unwrap() {
        row[name] = value.clone();
    }
    insert(app, "skus", row)
}

/// What migration 120 does for SKUs that only carry a category name: one top-level
/// category per lower(trim(name)), its shop section by that name. Returns their IDs by key.
fn backfill_categories(app: &TestApp) -> BTreeMap<String, String> {
    let keys = app.rows(
        "SELECT DISTINCT lower(btrim(category)) AS key FROM skus
         WHERE category_id IS NULL AND btrim(coalesce(category, '')) <> ''",
        &[],
    );
    let mut categories = BTreeMap::new();
    for row in keys {
        let key = text(&row["key"]);
        let id = ensure_category(app, key);
        app.sql(
            "UPDATE skus SET category_id = $1::uuid
             WHERE lower(btrim(category)) = $2 AND category_id IS NULL",
            &[&id, key],
        );
        categories.insert(key.to_owned(), id);
    }
    categories
}

/// Python's `ProductGroup` with a `ProductGroupVariant` for each SKU, finishes 1, 2, ...
fn group(app: &TestApp, title: &str, sku_ids: &[&String]) {
    let finishes: Vec<String> = (1..=sku_ids.len()).map(|n| n.to_string()).collect();
    let options = json!({"Finish": finishes});
    let group = json!({"title": title, "options": options});
    let group_id = insert(app, "product_groups", group);
    for (sku_id, finish) in sku_ids.iter().zip(&finishes) {
        insert(
            app,
            "product_group_variants",
            json!({
                "product_group_id": group_id,
                "source_sku_id": sku_id,
                "options": {"Finish": finish},
                "option_signature": format!("{{\"Finish\":\"{finish}\"}}"),
            }),
        );
    }
}

#[actix_web::test]
async fn test_auto_publish_feeds_photographed_unhidden_shop_category_skus() {
    let app = TestApp::new().await;
    let with_photo = || json!({});
    let no_photo = || json!({"photo_storage_key": null});
    let hidden = || json!({"storefront_hidden": true});
    let add =
        |our_ref: &str, category: &str, fields| shop_sku(&app, our_ref, Some(category), fields);
    let sofa = add("AP-SOFA", "  sofas ", with_photo());
    // Published by hand today but has no photo: drops off when the setting turns on.
    let published = json!({"photo_storage_key": null, "storefront_published": true});
    add("AP-OLD", "Bedroom", published);
    add("AP-HIDDEN", "Dining Room", hidden());
    add("AP-RUG", "Rugs", with_photo());
    // Non-ASCII: SQL alone decides the category, so the row maps or drops, never null.
    add("AP-TR", "DİNİNG ROOM", with_photo());
    // The rule is per SKU: only G-1 and G-2 qualify. They map to different shop
    // categories, so the first SKU code names the group's category.
    let shown = [
        add("AP-G-1", "Coffee and Lamp Tables", with_photo()),
        add("AP-G-2", "Bedroom", with_photo()),
        add("AP-G-3", "Consoles and TV Units", no_photo()),
        add("AP-G-4", "Bedroom", hidden()),
        add("AP-G-5", "Rugs", with_photo()),
    ];
    // A group with no qualifying member stays off the shop.
    let unshown = [
        add("AP-H-1", "Bedroom", no_photo()),
        add("AP-H-2", "Rugs", with_photo()),
    ];
    // The shop section now comes from the category row (migration 120 backfills it).
    backfill_categories(&app);
    group(&app, "Side table", &shown.each_ref());
    group(&app, "Bed", &unshown.each_ref());

    // Off: today's feed, selected by storefront_published, with no new keys.
    let off = products(&shop(&app, false).await, "").await;
    assert_eq!(off.keys().collect::<Vec<_>>(), ["AP-OLD"]);
    assert_eq!(off["AP-OLD"].get("shop_category"), None);
    assert_eq!(off["AP-OLD"].get("photo_token"), None);

    let shop = shop(&app, true).await;
    let on = products(&shop, "").await;
    let mut categories = field(&on, "shop_category");
    // How the database lowercases İ depends on its collation; either way it is never null.
    let dotted = categories.remove("AP-TR").unwrap_or("dining-room");
    assert_eq!(dotted, "dining-room");
    assert_eq!(
        categories,
        BTreeMap::from([
            ("AP-G-1", "coffee-console-tables"),
            ("AP-G-2", "coffee-console-tables"),
            ("AP-SOFA", "sofas-armchairs"),
        ])
    );
    // Auto-publish sends photo tokens even with the photo-token setting off.
    assert!(
        field(&on, "photo_token")
            .values()
            .all(|token| token.len() == 64)
    );

    app.sql(
        "UPDATE skus SET storefront_hidden = true WHERE id = $1::uuid",
        &[&sofa],
    );
    assert!(!products(&shop, "").await.contains_key("AP-SOFA"));
}

#[actix_web::test]
async fn test_feed_sends_sell_rules_only_when_requested() {
    let app = TestApp::new().await;
    let published = || json!({"storefront_published": true});
    let pair = shop_sku(&app, "SR-PAIR", None, published());
    set_sell_rule(&app, &pair, 2, 4);
    shop_sku(&app, "SR-ONE", None, published());
    let shop = shop(&app, false).await;

    // Absent by default: an older strict commerce contract rejects unknown keys.
    let plain = products(&shop, "").await;
    assert_eq!(plain["SR-PAIR"].get("sell_multiple"), None);
    assert_eq!(plain["SR-PAIR"].get("min_quantity"), None);
    let ruled = products(&shop, "?include_sell_rules=true").await;
    for (code, multiple, minimum) in [("SR-PAIR", 2, 4), ("SR-ONE", 1, 1)] {
        assert_eq!(ruled[code]["sell_multiple"], multiple, "{code}");
        assert_eq!(ruled[code]["min_quantity"], minimum, "{code}");
    }
    // Independent of the other opt-ins.
    assert_eq!(ruled["SR-PAIR"].get("swatch_hex"), None);
}

#[actix_web::test]
async fn test_shop_section_follows_the_category_row_through_a_rename() {
    let app = TestApp::new().await;
    let shop = shop(&app, true).await;
    shop_sku(&app, "SS-SOFA", Some("Sofas"), json!({}));
    shop_sku(&app, "SS-RUG", Some("Rugs"), json!({}));
    shop_sku(&app, "SS-NONE", None, json!({}));
    let categories = backfill_categories(&app);
    let before = products(&shop, "").await;
    assert_eq!(before["SS-SOFA"]["shop_category"], "sofas-armchairs");
    // A category with no shop section, and a SKU with no category, stay off the shop
    // exactly as an unmapped name did.
    assert!(!before.contains_key("SS-RUG") && !before.contains_key("SS-NONE"));

    // Renaming the category (the service cascades the name to skus.category) keeps the section.
    let sofas = &categories["sofas"];
    app.sql(
        "UPDATE sku_categories SET name = 'Lounge seating' WHERE id = $1::uuid",
        &[sofas],
    );
    app.sql(
        "UPDATE skus SET category = 'Lounge seating' WHERE category_id = $1::uuid",
        &[sofas],
    );
    let after = products(&shop, "").await;
    assert_eq!(after["SS-SOFA"]["shop_category"], "sofas-armchairs");

    // Giving the rug category a section puts its SKUs on the shop; clearing it takes them off.
    app.sql(
        "UPDATE sku_categories SET shop_category = 'bedroom' WHERE id = $1::uuid",
        &[&categories["rugs"]],
    );
    let with_rug = products(&shop, "").await;
    assert_eq!(with_rug["SS-RUG"]["shop_category"], "bedroom");
    app.sql(
        "UPDATE sku_categories SET shop_category = NULL WHERE id = $1::uuid",
        &[sofas],
    );
    assert!(!products(&shop, "").await.contains_key("SS-SOFA"));
}

#[actix_web::test]
async fn test_feed_sends_shop_subcategory_only_when_requested_and_on_the_shop() {
    let app = TestApp::new().await;
    let sofas = ensure_category(&app, "Sofas");
    let bedroom = ensure_category(&app, "Bedroom");
    let below = |parent: &str, name: &str, archived: bool| {
        let row = json!({"name": name, "parent_id": parent, "is_archived": archived});
        insert(&app, "sku_categories", row)
    };
    let corner = below(&sofas, "  Corner sofas ", false);
    let retired = below(&sofas, "Retired", true);
    let beds = below(&bedroom, "Beds", false);
    let add = |our_ref: &str, name: &str, category: &str, sub: Option<&str>| {
        let fields = json!({
            "category_id": category,
            "subcategory_id": sub,
            "storefront_published": true,
        });
        shop_sku(&app, our_ref, Some(name), fields)
    };
    let cornered = add("SC-CORNER", "Sofas", &sofas, Some(&corner));
    add("SC-PLAIN", "Sofas", &sofas, None);
    // An archived sub-category falls back to the top-level name, as for no sub-category.
    add("SC-RETIRED", "Sofas", &sofas, Some(&retired));
    // Group members with different sub-categories take the first SKU code's value.
    let members = [
        add("SC-G-1", "Bedroom", &bedroom, Some(&beds)),
        add("SC-G-2", "Sofas", &sofas, Some(&corner)),
    ];
    group(&app, "Bed", &members.each_ref());
    let opt_in = "?include_shop_subcategory=true";
    let absent = |products: &BTreeMap<String, Value>| {
        products
            .values()
            .all(|row| row.get("shop_subcategory").is_none())
    };

    // Neither auto-publish nor curated: no shop_category, so no shop_subcategory either.
    let by_hand = shop(&app, false).await;
    let off = products(&by_hand, opt_in).await;
    assert!(!off.is_empty() && absent(&off));

    let automatic = shop(&app, true).await;
    let plain = products(&automatic, "").await;
    assert!(absent(&plain));
    let on = products(&automatic, opt_in).await;
    assert_eq!(
        field(&on, "shop_subcategory"),
        BTreeMap::from([
            ("SC-CORNER", "Corner sofas"),
            ("SC-PLAIN", "Sofas"),
            ("SC-RETIRED", "Sofas"),
            ("SC-G-1", "Beds"),
            ("SC-G-2", "Beds"),
        ])
    );
    // The opt-in adds exactly one key.
    let mut one_more = keys(&plain["SC-CORNER"]);
    one_more.insert("shop_subcategory");
    assert_eq!(keys(&on["SC-CORNER"]), one_more);

    // Curated mode carries shop_category too, so it carries the shelf as well.
    app.sql("UPDATE teams SET storefront_curated_catalogue = true", &[]);
    app.sql(
        "UPDATE skus SET storefront_catalogue_selected = true WHERE id = $1::uuid",
        &[&cornered],
    );
    let curated = products(&by_hand, opt_in).await;
    assert_eq!(
        field(&curated, "shop_subcategory"),
        BTreeMap::from([("SC-CORNER", "Corner sofas")])
    );
}

/// Python tests the stored keys for truth: a blank one is no photo, and slot 6 needs slot 5.
#[actix_web::test]
async fn blank_photo_keys_are_absent_from_the_feed_and_the_photo_route() {
    let app = TestApp::new().await;
    let blank = json!({
        "storefront_published": true,
        "gallery_photo_keys": ["photos/front.jpg", "photos/side.jpg", "photos/back.jpg"],
        "setting_photo_storage_key": "",
        "detail_photo_storage_key": "",
        "second_detail_photo_storage_key": "photos/second-detail.jpg",
    });
    let sku_id = shop_sku(&app, "BLANK-KEYS", None, blank);
    let shop = shop(&app, false).await;
    let query = "?catalogue_version=2&include_setting_photo=true&include_detail_photo=true\
                 &include_second_detail_photo=true";
    let row = &products(&shop, query).await["BLANK-KEYS"];
    assert_eq!(
        row["gallery_photo_tokens"],
        json!(["front", "side", "back"])
    );
    for token in [
        "setting_photo_token",
        "detail_photo_token",
        "second_detail_photo_token",
    ] {
        assert_eq!(row.get(token), Some(&Value::Null), "{token}");
    }
    for slot in [4, 5, 6] {
        let photo = format!("{PRODUCTS}/{sku_id}/photo?slot={slot}");
        assert_eq!(shop.get(&photo).await.status(), 404, "slot {slot}");
    }
}

/// The shop names a variant from its options in the order they arrive: PostgreSQL's order for
/// a stored object, shorter names first, and not the alphabet.
#[actix_web::test]
async fn the_feed_keeps_the_stored_order_of_variant_options() {
    let app = TestApp::new().await;
    let sku_id = shop_sku(&app, "ORDERED", None, json!({"storefront_published": true}));
    let group = json!({
        "title": "Ordered chair",
        "options": {"Colour": ["Sand"], "Size": ["Large"]},
        "storefront_published": true,
    });
    let variant = json!({
        "product_group_id": insert(&app, "product_groups", group),
        "source_sku_id": sku_id,
        "options": {"Colour": "Sand", "Size": "Large"},
        "option_signature": "ordered",
    });
    insert(&app, "product_group_variants", variant);
    let row = only_product(&shop(&app, false).await).await;
    let options: Vec<_> = row["options"].as_object().unwrap().iter().collect();
    assert_eq!(
        json!(options),
        json!([["Size", "Large"], ["Colour", "Sand"]])
    );
}
