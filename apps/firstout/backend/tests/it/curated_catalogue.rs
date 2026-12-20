//! The owner's reviewed catalogue ZIP: galleries, groups, extra photos and the shop's feed.

use std::fs;

use actix_web::{http::Method, rt};
use serde_json::{Value, json};

use crate::support::{
    Client, Response, TestApp,
    factories::{
        catalogue::ensure_category,
        concurrency::RowLock,
        curated_archive::{catalogue, extra_photos, upload_archive},
        photos::{jpeg, sha256, stored_jpegs},
        rows::column,
        storefront::{PRODUCTS, feed, shop},
    },
    row,
};

fn photo(shade: u8) -> Vec<u8> {
    jpeg(65, 65, shade)
}

fn tokens(photos: &[Vec<u8>]) -> Value {
    photos.iter().map(|photo| sha256(photo)).collect()
}

async fn upload_photo(owner: &Client, sku_id: &str, data: &[u8]) -> Response {
    owner
        .request(Method::POST, &format!("/api/v1/skus/{sku_id}/photo"))
        .multipart(&[], &[("photo", "primary.jpg", "image/jpeg", data)])
        .send()
        .await
}

/// A SKU in the Armchairs category at this price, with a primary photo when given.
async fn create(
    app: &TestApp,
    owner: &Client,
    our_ref: &str,
    retail_ex_vat: &str,
    primary: Option<&[u8]>,
) -> String {
    ensure_category(app, "Armchairs");
    let body = json!({
        "our_ref": our_ref,
        "name": format!("Original {our_ref}"),
        "design": our_ref,
        "fabric": "Legacy fabric",
        "category": "Armchairs",
        "carton_count": 3,
    });
    let created = owner.post("/api/v1/skus", body).await.expect(201);
    let sku_id = created["id"].as_str().unwrap().to_owned();
    let price = json!({"retail_ex_vat": retail_ex_vat});
    let path = format!("/api/v1/skus/{sku_id}");
    owner.patch(&path, price).await.expect(200);
    if let Some(primary) = primary {
        upload_photo(owner, &sku_id, primary).await.expect(200);
    }
    sku_id
}

async fn staff_photo(owner: &Client, sku_id: &str, slot: usize) -> Response {
    let path = format!("/api/v1/skus/{sku_id}/photo?slot={slot}");
    owner.get(&path).await
}

async fn shop_photo(shop: &Client, sku_id: &str, slot: usize) -> Response {
    let path = format!("{PRODUCTS}/{sku_id}/photo?slot={slot}");
    shop.get(&path).await
}

#[track_caller]
fn assert_image(response: &Response, expected: &[u8]) {
    assert_eq!(response.status(), 200, "{}", response.text());
    assert!(response.bytes() == expected, "another image");
}

#[track_caller]
fn assert_refused(response: &Response, part: &str) {
    assert_eq!(response.status(), 400, "{}", response.text());
    assert!(response.text().contains(part), "{}", response.text());
}

fn skus_in(feed: &Value) -> Vec<&str> {
    let products = feed["products"].as_array().unwrap();
    let skus = products.iter().map(|product| product["sku"].as_str());
    skus.map(Option::unwrap).collect()
}

#[actix_web::test]
async fn test_supplemental_photos_keep_studio_and_selection_and_use_distinct_ops_slots() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let shop = shop(&app, true).await;
    let import = async |archive: &[u8], apply: bool, scope: &str| {
        upload_archive(&owner, archive, apply, Some(scope)).await
    };

    let listed = create(&app, &owner, "LISTED", "1200", None).await;
    let private = create(&app, &owner, "PRIVATE", "1200", Some(&photo(12))).await;
    let no_primary = create(&app, &owner, "NO-PRIMARY", "1200", None).await;
    let (listed, private, no_primary) = (&*listed, &*private, &*no_primary);
    let mut views = [photo(20), photo(45), photo(80)];
    let (detail, setting, private_setting) = (photo(106), photo(140), photo(170));
    let selected = catalogue(&[(listed, "LISTED", &views)]).build();
    import(&selected, true, "catalogue").await.expect(200);

    // The importer accepts the same filenames when reviewed image bytes change.
    let sku_url = format!("/api/v1/skus/{listed}");
    let current_thumb = async || {
        let sku = owner.get(&sku_url).await.expect(200);
        let version = sku["photo_version"].as_str().unwrap().to_owned();
        let thumb = format!("{sku_url}/photo?size=thumb&v={version}");
        let thumb = owner.get(&thumb).await;
        assert_eq!(thumb.status(), 200, "{}", thumb.text());
        let etag = thumb.header("etag").unwrap().to_owned();
        (version, etag, thumb.bytes().to_vec())
    };
    let before = current_thumb().await;
    views[0] = photo(21);
    let replaced = catalogue(&[(listed, "LISTED", &views)]).build();
    import(&replaced, true, "catalogue").await.expect(200);
    let after = current_thumb().await;
    assert_ne!(before.0, after.0);
    assert_ne!(before.1, after.1);
    assert!(before.2 != after.2, "the small copy did not change");
    let private_primary = staff_photo(&owner, private, 1).await.bytes().to_vec();

    let second_detail = photo(195);
    let second_detail_only =
        extra_photos(&[(listed, "LISTED", &[("second_detail", &second_detail)])]);
    let missing_first = import(&second_detail_only, true, "photos").await;
    assert_refused(&missing_first, "require a first detail photo");
    let private_second = extra_photos(&[(
        private,
        "PRIVATE",
        &[("detail", &detail), ("second_detail", &second_detail)],
    )]);
    let private_second = import(&private_second, true, "photos").await;
    assert_refused(&private_second, "require a curated storefront gallery");
    assert_eq!(shop_photo(&shop, listed, 6).await.status(), 404);

    let detail_only = extra_photos(&[(listed, "LISTED", &[("detail", &detail)])]);
    let batch = extra_photos(&[
        (listed, "LISTED", &[("detail", &detail)]),
        (private, "PRIVATE", &[("setting", &private_setting)]),
        (no_primary, "NO-PRIMARY", &[("setting", &private_setting)]),
    ]);
    for incorrect_scope in ["catalogue", "sku"] {
        let denied = import(&batch, true, incorrect_scope).await;
        assert_eq!(denied.status(), 400, "{}", denied.text());
    }
    let wrong_code = extra_photos(&[
        (listed, "LISTED", &[("detail", &detail)]),
        (no_primary, "WRONG-CODE", &[("setting", &private_setting)]),
    ]);
    let denied = import(&wrong_code, true, "photos").await;
    assert_eq!(denied.status(), 400, "{}", denied.text());
    let mut receipt = json!({
        "applied": false,
        "selected_skus": 3,
        "gallery_images": 3,
        "groups": 0,
        "held_without_price": [],
    });
    let preview = import(&batch, false, "photos").await;
    assert_eq!(preview.expect(200), receipt);
    assert_eq!(stored_jpegs(&app, "detail"), 0);
    assert_eq!(stored_jpegs(&app, "setting"), 0);

    let applied = import(&batch, true, "photos").await;
    receipt["applied"] = json!(true);
    assert_eq!(applied.expect(200), receipt);
    import(&detail_only, true, "photos").await.expect(200);
    assert_eq!(stored_jpegs(&app, "detail"), 1);
    assert_image(&staff_photo(&owner, private, 1).await, &private_primary);
    assert_image(&staff_photo(&owner, private, 2).await, &private_setting);
    assert_eq!(shop_photo(&shop, private, 4).await.status(), 404);
    let no_primary_path = format!("/api/v1/skus/{no_primary}");
    let secondary_only = owner.get(&no_primary_path).await.expect(200);
    assert_eq!(secondary_only.get("photo_storage_key"), Some(&Value::Null));
    assert_eq!(secondary_only["gallery_photo_count"], 1);
    assert_image(&staff_photo(&owner, no_primary, 1).await, &private_setting);
    assert_eq!(shop_photo(&shop, no_primary, 1).await.status(), 404);
    let legacy_upload = upload_photo(&owner, no_primary, &photo(54)).await;
    assert_eq!(legacy_upload.expect(200)["gallery_photo_count"], 2);
    assert_image(&staff_photo(&owner, no_primary, 2).await, &private_setting);
    assert_eq!(shop_photo(&shop, no_primary, 1).await.status(), 404);
    assert_image(&staff_photo(&owner, listed, 4).await, &detail);
    assert_eq!(staff_photo(&owner, listed, 5).await.status(), 404);
    assert_eq!(shop_photo(&shop, listed, 4).await.status(), 404);
    assert_image(&shop_photo(&shop, listed, 5).await, &detail);

    for repeated in [&detail, &views[0]] {
        let repeated = extra_photos(&[(listed, "LISTED", &[("setting", repeated)])]);
        let denied = import(&repeated, true, "photos").await;
        assert_eq!(denied.status(), 400, "{}", denied.text());
    }
    let appended = extra_photos(&[(listed, "LISTED", &[("setting", &setting)])]);
    import(&appended, true, "photos").await.expect(200);
    for (slot, photo) in [(4, &setting), (5, &detail)] {
        assert_image(&staff_photo(&owner, listed, slot).await, photo);
        assert_image(&shop_photo(&shop, listed, slot).await, photo);
    }
    let sku = owner.get(&sku_url).await.expect(200);
    assert_eq!(sku["gallery_photo_count"], 5);
    assert_eq!(sku["name"], "Arched Chair");
    assert_eq!(sku["retail_ex_vat"], "1200.00");

    let query = "?catalogue_version=2&include_setting_photo=true";
    let baseline = feed(&shop, query).await;
    let extended = feed(&shop, &format!("{query}&include_detail_photo=true")).await;
    assert_eq!(skus_in(&extended), ["LISTED"]);
    assert_eq!(baseline["products"][0].get("detail_photo_token"), None);
    let product = &extended["products"][0];
    assert_eq!(product["setting_photo_token"], sha256(&setting));
    assert_eq!(product["detail_photo_token"], sha256(&detail));
    assert_eq!(product["gallery_photo_tokens"], tokens(&views));
    assert_eq!(product.get("second_detail_photo_token"), None);

    for duplicate in views.iter().chain([&setting, &detail]) {
        let duplicate = extra_photos(&[(listed, "LISTED", &[("second_detail", duplicate)])]);
        let rejected = import(&duplicate, true, "photos").await;
        assert_eq!(rejected.status(), 400, "{}", rejected.text());
    }

    let mut receipt = json!({
        "applied": false,
        "selected_skus": 1,
        "gallery_images": 1,
        "groups": 0,
        "held_without_price": [],
    });
    let preview = import(&second_detail_only, false, "photos").await;
    assert_eq!(preview.expect(200), receipt);
    assert_eq!(stored_jpegs(&app, "second_detail"), 0);
    receipt["applied"] = json!(true);
    for _ in 0..2 {
        let applied = import(&second_detail_only, true, "photos").await;
        assert_eq!(applied.expect(200), receipt);
    }
    assert_eq!(stored_jpegs(&app, "second_detail"), 1);

    let later = extra_photos(&[(listed, "LISTED", &[("detail", &second_detail)])]);
    let later = import(&later, true, "photos").await;
    assert_eq!(later.status(), 400, "{}", later.text());
    let studio = [views[0].clone(), views[1].clone(), second_detail.clone()];
    let studio = catalogue(&[(listed, "LISTED", &studio)]).build();
    let studio = import(&studio, true, "sku").await;
    assert_eq!(studio.status(), 400, "{}", studio.text());
    let all = views.iter().chain([&setting, &detail, &second_detail]);
    for (slot, image) in (1..).zip(all) {
        assert_image(&staff_photo(&owner, listed, slot).await, image);
        assert_image(&shop_photo(&shop, listed, slot).await, image);
    }
    let updated = owner.get(&sku_url).await.expect(200);
    assert_eq!(updated["gallery_photo_count"], 6);
    assert_eq!(updated["name"], sku["name"]);
    assert_eq!(updated["retail_ex_vat"], sku["retail_ex_vat"]);

    let legacy = feed(&shop, "?catalogue_version=2&include_detail_photo=true").await;
    let version_one = feed(&shop, "?include_second_detail_photo=true").await;
    let (legacy, version_one) = (&legacy["products"][0], &version_one["products"][0]);
    assert_eq!(legacy["sku"], "LISTED");
    assert_eq!(legacy.get("second_detail_photo_token"), None);
    assert!(version_one.is_object());
    assert_eq!(version_one.get("detail_photo_token"), None);
    assert_eq!(version_one.get("second_detail_photo_token"), None);
    for query in [
        "?catalogue_version=2&include_detail_photo=true&include_second_detail_photo=true",
        "?catalogue_version=2&include_second_detail_photo=true",
    ] {
        let opted_in = feed(&shop, query).await;
        assert_eq!(skus_in(&opted_in), ["LISTED"], "{query}");
        let product = &opted_in["products"][0];
        assert_eq!(product["detail_photo_token"], sha256(&detail));
        assert_eq!(product["second_detail_photo_token"], sha256(&second_detail));
    }
}

/// Python uploads the primary photo from inside the import's staging step. Here both
/// requests wait for the business's row: the upload came first, and the import had already
/// looked at the SKU and stored its photo.
#[actix_web::test]
async fn test_supplemental_apply_conflicts_if_a_primary_photo_arrives_during_staging() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let code = "PRIMARY-RACE";
    let body = json!({"our_ref": code, "name": code, "design": code, "fabric": "Leather"});
    let created = owner.post("/api/v1/skus", body).await.expect(201);
    let sku_id = created["id"].as_str().unwrap().to_owned();
    let sku_url = format!("/api/v1/skus/{sku_id}");
    let setting = photo(112);
    let package = extra_photos(&[(&sku_id, code, &[("setting", &setting)])]);

    let mut team = RowLock::hold_key(
        &app,
        "SELECT id FROM teams WHERE id = $1::uuid",
        &app.team_id().to_string(),
    );
    let (client, id) = (owner.clone(), sku_id.clone());
    let upload = rt::spawn(async move { upload_photo(&client, &id, &photo(65)).await });
    team.wait_for_waiting(1).await;
    let (client, archive) = (owner.clone(), package.clone());
    let import =
        rt::spawn(async move { upload_archive(&client, &archive, true, Some("photos")).await });
    team.wait_for_waiting(2).await;
    assert_eq!(stored_jpegs(&app, "setting"), 1, "the photo is not staged");
    team.release();
    upload.await.unwrap().expect(200);
    let conflicted = import.await.unwrap();
    assert_eq!(conflicted.status(), 409, "{}", conflicted.text());
    assert!(
        conflicted
            .text()
            .contains("SKU primary photo changed during import")
    );
    let after = owner.get(&sku_url).await.expect(200);
    assert!(after["photo_storage_key"].is_string());
    assert_eq!(after["gallery_photo_count"], 0);
    assert_eq!(staff_photo(&owner, &sku_id, 2).await.status(), 404);

    let retried = upload_archive(&owner, &package, true, Some("photos")).await;
    retried.expect(200);
    assert_image(&staff_photo(&owner, &sku_id, 2).await, &setting);
}

#[actix_web::test]
async fn test_apply_is_scoped_repeatable_and_adds_gallery_to_only_the_opt_in_feed() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let shop = shop(&app, true).await;
    let import = async |archive: &[u8], apply: bool, scope: Option<&str>| {
        upload_archive(&owner, archive, apply, scope).await
    };

    let first_id = create(&app, &owner, "RED", "1400.00", None).await;
    let second_id = create(&app, &owner, "ORANGE", "1400.00", None).await;
    let old = photo(150);
    let retained_id = create(&app, &owner, "RETAINED", "1400.00", Some(&old)).await;
    let excluded_id = create(&app, &owner, "EXCLUDED", "1400.00", Some(&old)).await;
    let (first_id, second_id) = (&*first_id, &*second_id);
    let (retained_id, excluded_id) = (&*retained_id, &*excluded_id);
    let first_photos = [20, 31, 42].map(photo);
    let second_photos = [88, 99, 110].map(photo);
    let first = (first_id, "RED", &first_photos);
    let second = (second_id, "ORANGE", &second_photos);
    let package = catalogue(&[first, second])
        .retaining(retained_id, "RETAINED")
        .build();
    let before = feed(&shop, "").await;
    assert_eq!(skus_in(&before), ["EXCLUDED", "RETAINED"]);
    let original = shop.get(&format!("{PRODUCTS}/{retained_id}/photo")).await;
    assert_eq!(original.status(), 200);
    let original = original.bytes().to_vec();

    let wrong = catalogue(&[first, second])
        .retaining(excluded_id, "WRONG")
        .build();
    let denied = import(&wrong, true, None).await;
    assert_eq!(denied.status(), 400, "{}", denied.text());
    assert_eq!(stored_jpegs(&app, "curated"), 0);
    let preview = import(&package, false, None).await;
    assert_eq!(
        preview.expect(200),
        json!({
            "applied": false,
            "selected_skus": 3,
            "gallery_images": 6,
            "groups": 1,
            "held_without_price": [],
        })
    );
    assert_eq!(stored_jpegs(&app, "curated"), 0);
    let first_path = format!("/api/v1/skus/{first_id}");
    let untouched = owner.get(&first_path).await.expect(200);
    assert_eq!(untouched["name"], "Original RED");
    let applied = import(&package, true, None).await.expect(200);
    assert_eq!(applied["applied"], true);

    let details = owner.get(&first_path).await.expect(200);
    assert_eq!(details["name"], "Arched Chair");
    assert_eq!(details["width_cm"], 74.5);
    assert_eq!(details["depth_cm"], 85.0);
    assert_eq!(details["fabric"], "Upholstery RED");
    assert_eq!(details["notes"], "Internal swatch reference");
    assert_eq!(details["piece_count"], 2);
    assert_eq!(details["carton_count"], 3);
    assert_eq!(details["is_kit"], false);
    assert_eq!(details["gallery_photo_count"], 3);

    let v2 = feed(&shop, "?catalogue_version=2").await;
    assert_eq!(v2["curated_catalogue"], true);
    assert_eq!(skus_in(&v2), ["ORANGE", "RED", "RETAINED"]);
    let red = row(&v2["products"], "sku", "RED");
    let orange = row(&v2["products"], "sku", "ORANGE");
    let group = &red["product_group_id"];
    assert!(group.is_string());
    assert_eq!(&orange["product_group_id"], group);
    assert_eq!(red["options"], json!({"Colour": "RED"}));
    assert_eq!(red["gallery_photo_tokens"], tokens(&first_photos));
    let sizes = &red["dimensions_cm"];
    assert_eq!(sizes["width"], 74.5);
    assert_eq!(sizes["depth"], 85.0);
    assert_eq!(sizes.get("height"), Some(&Value::Null));
    assert_eq!(sizes.get("diameter"), Some(&Value::Null));
    assert_eq!(sizes.as_object().unwrap().len(), 4);
    assert_eq!(red["piece_count"], 2);
    assert_eq!(red.get("notes"), None);
    let kept = row(&v2["products"], "sku", "RETAINED");
    assert_eq!(kept["name"], "Original RETAINED");
    assert_eq!(kept.get("gallery_photo_tokens"), None);
    assert_eq!(kept.get("dimensions_cm"), Some(&Value::Null));
    assert_eq!(kept.get("piece_count"), Some(&Value::Null));
    let old_feed = feed(&shop, "").await;
    for product in old_feed["products"].as_array().unwrap() {
        for key in ["gallery_photo_tokens", "dimensions_cm", "piece_count"] {
            assert_eq!(product.get(key), None, "{key}");
        }
    }
    assert_eq!(old_feed.get("curated_catalogue"), None);
    for (slot, image) in (1..).zip(&first_photos) {
        assert_image(&shop_photo(&shop, first_id, slot).await, image);
        assert_image(&staff_photo(&owner, first_id, slot).await, image);
    }
    let shop_default = async |sku_id: &str| {
        let path = format!("{PRODUCTS}/{sku_id}/photo");
        shop.get(&path).await
    };
    assert_image(&shop_default(retained_id).await, &original);
    assert_eq!(shop_default(excluded_id).await.status(), 404);
    assert_eq!(shop_photo(&shop, retained_id, 2).await.status(), 404);

    import(&package, true, None).await.expect(200);
    let refreshed = feed(&shop, "?catalogue_version=2").await;
    let replayed = row(&refreshed["products"], "sku", "RED");
    assert_eq!(&replayed["product_group_id"], group);
    assert_eq!(
        replayed["gallery_photo_tokens"],
        red["gallery_photo_tokens"]
    );
    assert_eq!(stored_jpegs(&app, "curated"), 6);
    let primary = |sku_id: &str| column(&app, "skus", "photo_storage_key", sku_id);
    assert_eq!(primary(first_id), Value::Null);

    // A replacement can take over the same option in the existing family.
    let replacement_id = create(&app, &owner, "CHERRY", "1400.00", None).await;
    let replacement_photos = [48, 60, 72].map(photo);
    let replacement = (&*replacement_id, "CHERRY", &replacement_photos);
    let update = catalogue(&[replacement, second])
        .retaining(retained_id, "RETAINED")
        .colour("CHERRY", "RED")
        .build();
    import(&update, true, None).await.expect(200);
    let changed = feed(&shop, "?catalogue_version=2").await;
    assert_eq!(skus_in(&changed), ["CHERRY", "ORANGE", "RETAINED"]);
    let cherry = row(&changed["products"], "sku", "CHERRY");
    assert_eq!(&cherry["product_group_id"], group);
    assert_eq!(cherry["options"], json!({"Colour": "RED"}));

    let retained_path = format!("/api/v1/skus/{retained_id}");
    let retained_in_feed = async || {
        let feed = feed(&shop, "?catalogue_version=2").await;
        row(&feed["products"], "sku", "RETAINED").clone()
    };
    let legacy_details = json!({"width_cm": 180, "piece_count": 2});
    owner
        .patch(&retained_path, legacy_details)
        .await
        .expect(200);
    let with_details = retained_in_feed().await;
    assert_eq!(with_details["dimensions_cm"]["width"], 180.0);
    assert_eq!(with_details["piece_count"], 2);
    assert_eq!(with_details.get("gallery_photo_tokens"), None);

    let cleared = json!({"width_cm": null, "piece_count": null});
    owner.patch(&retained_path, cleared).await.expect(200);
    let without_details = retained_in_feed().await;
    assert_eq!(without_details.get("dimensions_cm"), Some(&Value::Null));
    assert_eq!(without_details.get("piece_count"), Some(&Value::Null));

    let studio = [86, 94, 102].map(photo);
    let single = catalogue(&[(retained_id, "RETAINED", &studio)])
        .keeping_photo_as_setting()
        .build();
    let with_setting = [original.clone(), studio[0].clone(), studio[1].clone()];
    let same_as_setting = || catalogue(&[(retained_id, "RETAINED", &with_setting)]);
    let legacy_key = primary(retained_id);
    assert!(!legacy_key.as_str().unwrap().is_empty());

    // A scope selection mistake cannot replace the workspace catalogue with this archive.
    let excluded_gallery = catalogue(&[(excluded_id, "EXCLUDED", &studio)])
        .keeping_photo_as_setting()
        .build();
    let missing_original = catalogue(&[(second_id, "ORANGE", &studio)])
        .keeping_photo_as_setting()
        .build();
    for (mistake, archive, apply, scope) in [
        ("single as catalogue", &single, true, None),
        ("catalogue as single", &package, true, Some("sku")),
        ("excluded", &excluded_gallery, true, Some("sku")),
        ("no original", &missing_original, false, Some("sku")),
    ] {
        let refused = import(archive, apply, scope).await;
        assert_eq!(refused.status(), 400, "{mistake}: {}", refused.text());
    }
    let keeps_duplicate = same_as_setting().keeping_photo_as_setting().build();
    for apply in [false, true] {
        let duplicate = import(&keeps_duplicate, apply, Some("sku")).await;
        assert_refused(&duplicate, "distinct");
    }
    let preview = import(&single, false, Some("sku")).await.expect(200);
    assert_eq!(preview["gallery_images"], 4);
    assert_eq!(stored_jpegs(&app, "setting"), 0);
    assert_eq!(shop_photo(&shop, retained_id, 4).await.status(), 404);

    for _ in 0..2 {
        let applied = import(&single, true, Some("sku")).await.expect(200);
        assert_eq!(applied["gallery_images"], 4);
    }
    assert_eq!(primary(retained_id), legacy_key);
    let stored = fs::read(legacy_key.as_str().unwrap()).unwrap();
    assert!(stored == original, "the original photo changed");
    assert_eq!(stored_jpegs(&app, "setting"), 1);
    // Even later reviews that leave the setting alone cannot duplicate it in studio.
    let duplicate = same_as_setting().build();
    for scope in ["catalogue", "sku"] {
        for apply in [false, true] {
            let refused = import(&duplicate, apply, Some(scope)).await;
            assert_refused(&refused, "distinct");
        }
    }

    let query = "?catalogue_version=2&include_setting_photo=true";
    let opted_in = feed(&shop, query).await;
    assert_eq!(skus_in(&opted_in), ["CHERRY", "ORANGE", "RETAINED"]);
    let cherry = row(&opted_in["products"], "sku", "CHERRY");
    let orange = row(&opted_in["products"], "sku", "ORANGE");
    assert_eq!(&cherry["product_group_id"], group);
    assert_eq!(&orange["product_group_id"], group);
    assert_eq!(cherry.get("setting_photo_token"), Some(&Value::Null));
    let updated = row(&opted_in["products"], "sku", "RETAINED");
    assert_eq!(updated["name"], "Arched Chair");
    assert_eq!(updated["setting_photo_token"], sha256(&original));
    assert_eq!(updated["gallery_photo_tokens"], tokens(&studio));
    for query in ["?catalogue_version=2", "?include_setting_photo=true"] {
        let legacy = feed(&shop, query).await;
        for product in legacy["products"].as_array().unwrap() {
            assert_eq!(product.get("setting_photo_token"), None, "{query}");
        }
    }

    for (slot, image) in (1..).zip(studio.iter().chain([&original])) {
        assert_image(&shop_photo(&shop, retained_id, slot).await, image);
        assert_image(&staff_photo(&owner, retained_id, slot).await, image);
    }
    let retained = owner.get(&retained_path).await.expect(200);
    assert_eq!(retained["gallery_photo_count"], 4);
    assert_eq!(shop_photo(&shop, excluded_id, 4).await.status(), 404);

    // Editing a selected member's studio gallery does not unlink the member.
    let member = catalogue(&[(second_id, "ORANGE", &studio)]).build();
    import(&member, true, Some("sku")).await.expect(200);
    let updated = feed(&shop, "?catalogue_version=2").await;
    let orange = row(&updated["products"], "sku", "ORANGE");
    assert_eq!(&orange["product_group_id"], group);
    assert_eq!(orange["options"], json!({"Colour": "ORANGE"}));
}

/// Sends the same multipart wire format a client uses to a real local Actix listener.
#[actix_web::test]
async fn curated_zip_success_and_refusal_over_http() {
    use crate::support::OWNER_EMAIL;
    use std::time::Duration;

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sku = create(&app, &owner, "LOOPBACK-CURATED", "50", None).await;
    let photos = [photo(37), photo(54), photo(71)];
    let archive = catalogue(&[(&sku, "LOOPBACK-CURATED", &photos)]).build();
    let refusal = json!({"detail":"Specify catalogue, sku, or photos as the import scope"});
    let receipt = json!({
        "applied": true, "selected_skus": 1, "gallery_images": 3, "groups": 0, "held_without_price": []
    });
    if std::env::var_os("FO_BRIDGE").is_some() {
        let declined = upload_archive(&owner, &archive, true, Some("unknown")).await;
        assert_eq!(declined.expect(400), refusal);
        let applied = upload_archive(&owner, &archive, true, Some("catalogue")).await;
        assert_eq!(applied.expect(200), receipt);
        assert_image(&staff_photo(&owner, &sku, 1).await, &photos[0]);
        return;
    }
    let token = app.token_for(OWNER_EMAIL).sign();
    let state = app.state().clone();
    let server = actix_web::HttpServer::new(move || firstout_backend::app::create(state.clone()))
        .workers(1)
        .bind(("127.0.0.1", 0))
        .unwrap();
    let base = format!("http://{}/api/v1", server.addrs()[0]);
    let server = server.run();
    let handle = server.handle();
    rt::spawn(server);

    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap();
    let post = |scope: &str| {
        let header = format!(
            "--review\r\nContent-Disposition: form-data; name=\"dry_run\"\r\n\r\nfalse\r\n\
             --review\r\nContent-Disposition: form-data; name=\"scope\"\r\n\r\n{scope}\r\n\
             --review\r\nContent-Disposition: form-data; name=\"archive\"; filename=\"review.zip\"\r\n\
             Content-Type: application/zip\r\n\r\n"
        );
        let body = [header.as_bytes(), &archive, b"\r\n--review--\r\n"].concat();
        client
            .post(format!("{base}/skus/curated-catalogue"))
            .header("host", "test")
            .bearer_auth(&token)
            .header("content-type", "multipart/form-data; boundary=review")
            .body(body)
            .send()
    };
    let declined = post("unknown").await.unwrap();
    assert_eq!(declined.status(), 400);
    assert_eq!(declined.json::<Value>().await.unwrap(), refusal);
    let applied = post("catalogue").await.unwrap();
    assert_eq!(applied.status(), 200);
    assert_eq!(applied.json::<Value>().await.unwrap(), receipt);
    let image = client
        .get(format!("{base}/skus/{sku}/photo?slot=1"))
        .header("host", "test")
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(image.status(), 200);
    assert_eq!(image.bytes().await.unwrap().as_ref(), photos[0]);
    handle.stop(false).await;
}

#[actix_web::test]
async fn curated_scopes_preserve_group_and_setting_without_storefront_routes() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let legacy = photo(30);
    let first = create(&app, &owner, "SCOPED-RED", "100", Some(&legacy)).await;
    let primary = staff_photo(&owner, &first, 1).await;
    assert_eq!(primary.status(), 200);
    let legacy = primary.bytes().to_vec();
    let second = create(&app, &owner, "SCOPED-BLUE", "100", None).await;
    let third = create(&app, &owner, "SCOPED-EXCLUDED", "100", None).await;
    let red = [photo(37), photo(54), photo(71)];
    let blue = [photo(38), photo(55), photo(72)];
    let bundle = catalogue(&[
        (&first, "SCOPED-RED", &red),
        (&second, "SCOPED-BLUE", &blue),
    ])
    .colour("SCOPED-RED", "Red")
    .colour("SCOPED-BLUE", "Blue")
    .build();
    let applied = upload_archive(&owner, &bundle, true, Some("catalogue"))
        .await
        .expect(200);
    assert_eq!(applied["groups"], 1);
    let links = || {
        app.value(
            "SELECT coalesce(jsonb_agg(to_jsonb(v) ORDER BY v.source_sku_id), '[]'::jsonb) AS value
         FROM product_group_variants v",
            &[],
        )
    };
    let initial_links = links();
    assert_eq!(initial_links.as_array().unwrap().len(), 2);
    assert_ne!(
        column(&app, "skus", "storefront_catalogue_selected", &third),
        "true"
    );
    upload_archive(&owner, &bundle, true, Some("catalogue"))
        .await
        .expect(200);
    assert_eq!(links(), initial_links);

    let new_studio = [photo(40), photo(60), photo(80)];
    let single = catalogue(&[(&first, "SCOPED-RED", &new_studio)])
        .keeping_photo_as_setting()
        .build();
    let preview = upload_archive(&owner, &single, false, Some("sku"))
        .await
        .expect(200);
    assert_eq!(preview["gallery_images"], 4);
    let applied = upload_archive(&owner, &single, true, Some("sku"))
        .await
        .expect(200);
    assert_eq!(applied["gallery_images"], 4);
    assert_eq!(links(), initial_links);
    assert_image(&staff_photo(&owner, &first, 1).await, &new_studio[0]);
    assert_image(&staff_photo(&owner, &first, 4).await, &legacy);
    assert_image(&staff_photo(&owner, &second, 1).await, &blue[0]);

    let detail = photo(70);
    let second_detail = photo(90);
    let extras = extra_photos(&[(
        &first,
        "SCOPED-RED",
        &[("detail", &detail), ("second_detail", &second_detail)],
    )]);
    upload_archive(&owner, &extras, true, Some("photos"))
        .await
        .expect(200);
    assert_image(&staff_photo(&owner, &first, 4).await, &legacy);
    assert_image(&staff_photo(&owner, &first, 5).await, &detail);
    assert_image(&staff_photo(&owner, &first, 6).await, &second_detail);
    assert_eq!(links(), initial_links);
}

#[actix_web::test]
async fn curated_denies_before_reading_the_upload_and_releases_the_connection() {
    use crate::support::OWNER_EMAIL;
    use std::{
        io::{Read, Write},
        net::TcpStream,
        time::Duration,
    };

    let app = TestApp::new().await;
    let state = app.state_with_pool(1);
    let server = actix_web::HttpServer::new(move || firstout_backend::app::create(state.clone()))
        .workers(1)
        .bind(("127.0.0.1", 0))
        .unwrap();
    let address = server.addrs()[0];
    let running = server.run();
    let handle = running.handle();
    rt::spawn(running);
    let upload = move |token: Option<String>| {
        let mut socket = TcpStream::connect(address).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let auth = token.map_or_else(String::new, |token| {
            format!("Authorization: Bearer {token}\r\n")
        });
        write!(socket, "POST /api/v1/skus/curated-catalogue HTTP/1.1\r\nHost: test\r\n{auth}Content-Type: multipart/form-data; boundary=held\r\nContent-Length: 100\r\n\r\n--held\r\n").unwrap();
        socket
    };
    let till = app.token_for("till@example.com").sign();
    let check = actix_web::web::block(move || {
        for (token, status) in [(None, 401), (Some(till), 403)] {
            let mut socket = upload(token);
            let mut buf = [0; 128];
            let got = socket.read(&mut buf).unwrap();
            let response = String::from_utf8_lossy(&buf[..got]);
            assert!(
                response.starts_with(&format!("HTTP/1.1 {status} ")),
                "{response}"
            );
        }
    })
    .await;
    let owner = app.token_for(OWNER_EMAIL).sign();
    let mut pending = upload(Some(owner.clone()));
    pending
        .set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    let mut unexpected = [0; 128];
    let still_waiting = actix_web::web::block(move || {
        let signal = pending.read(&mut unexpected).unwrap_err();
        assert!(matches!(
            signal.kind(),
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
        ));
        pending
    })
    .await
    .unwrap();
    let response = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(3))
        .build()
        .unwrap()
        .get(format!("http://{address}/api/v1/search?q=fixture"))
        .header("host", "test")
        .bearer_auth(owner)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    drop(still_waiting);
    handle.stop(false).await;
    check.unwrap();
}

#[actix_web::test]
async fn curated_refuses_invalid_manifest_before_staging_or_writing() {
    use crate::support::factories::curated_archive::zip;

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let id = create(&app, &owner, "MANIFEST-REFUSAL", "33", None).await;
    let reviewed = json!({"sku_id": id, "our_ref":"MANIFEST-REFUSAL"});
    let base = json!({"schema_version":1,"skus":[reviewed],"groups":[]});
    let exact = |field: &str, message: &str| json!({"detail":format!("Invalid catalogue manifest ({field}): {message}")});
    let mut cases = vec![
        (
            b"{".to_vec(),
            exact(
                "",
                "Invalid JSON: EOF while parsing an object at line 1 column 1",
            ),
            Vec::new(),
        ),
        (
            b"[]".to_vec(),
            exact("", "Input should be an object"),
            Vec::new(),
        ),
    ];
    for (field, value, location, message) in [
        (
            "detail_photo",
            Value::Null,
            "skus.0",
            "Value error, Supplemental photo rows allow only SKU identifiers and new photos",
        ),
        (
            "retain_current_photo_as_setting",
            Value::Null,
            "skus.0.retain_current_photo_as_setting",
            "Input should be a valid boolean",
        ),
        ("gallery", json!([]), "skus.0.gallery.0", "Field required"),
        (
            "gallery",
            json!(1),
            "skus.0.gallery",
            "Input should be a valid array",
        ),
    ] {
        let mut manifest = base.clone();
        manifest["skus"][0][field] = value;
        cases.push((
            serde_json::to_vec(&manifest).unwrap(),
            exact(location, message),
            Vec::new(),
        ));
    }
    let mut manifest = base.clone();
    manifest["groups"] = json!([{"title":"Fixture", "variants":[
        {"sku_id": id, "options":{"Colour":42}},
        {"sku_id": id, "options":{"Colour":"Blue"}}
    ]}]);
    cases.push((
        serde_json::to_vec(&manifest).unwrap(),
        exact(
            "groups.0.variants.0.options.Colour",
            "Input should be a valid string",
        ),
        Vec::new(),
    ));
    for version in [json!(true), json!(1.0)] {
        let mut manifest = base.clone();
        manifest["schema_version"] = version;
        let archive = zip(&[(
            "manifest.json".into(),
            serde_json::to_vec(&manifest).unwrap(),
        )]);
        let preview = upload_archive(&owner, &archive, false, None)
            .await
            .expect(200);
        assert_eq!(preview["applied"], false);
        assert_eq!(preview["selected_skus"], 1);
    }
    let mut manifest = base;
    let photos: Vec<_> = [35, 45, 55]
        .into_iter()
        .enumerate()
        .map(|(slot, shade)| (format!("photo{slot}.jpg"), photo(shade)))
        .collect();
    let gallery: Vec<_> = photos
        .iter()
        .map(|(name, data)| json!({"filename":name,"sha256":sha256(data)}))
        .collect();
    manifest["skus"][0]["gallery"] = json!(gallery);
    manifest["skus"][0]["name"] = json!("An edited name");
    for width in ["_ 12.50", "12.50 _"] {
        let mut malformed = manifest.clone();
        malformed["skus"][0]["width_cm"] = json!(width);
        cases.push((
            serde_json::to_vec(&malformed).unwrap(),
            exact("skus.0.width_cm", "Input should be a valid decimal"),
            photos.clone(),
        ));
    }
    let mut valid = manifest.clone();
    valid["skus"][0]["width_cm"] = json!("١_٢.٥٠");
    let mut valid_files = photos.clone();
    valid_files.push(("manifest.json".into(), serde_json::to_vec(&valid).unwrap()));
    manifest["skus"][0]["setting_photo"] = Value::Null;
    cases.push((
        serde_json::to_vec(&manifest).unwrap(),
        exact(
            "skus.0",
            "Value error, Supplemental photo rows allow only SKU identifiers and new photos",
        ),
        photos,
    ));

    for (body, expected, mut files) in cases {
        files.push(("manifest.json".into(), body));
        let answer = upload_archive(&owner, &zip(&files), true, None)
            .await
            .expect(400);
        assert_eq!(answer, expected);
    }
    assert_eq!(stored_jpegs(&app, "curated"), 0);
    assert_eq!(stored_jpegs(&app, "setting"), 0);
    let current = owner.get(&format!("/api/v1/skus/{id}")).await.expect(200);
    assert_eq!(current["name"], "Original MANIFEST-REFUSAL");
    assert_eq!(current.get("width_cm"), Some(&Value::Null));
    assert_eq!(current["gallery_photo_count"], 0);
    assert_eq!(
        column(&app, "skus", "storefront_catalogue_selected", &id),
        "false"
    );
    upload_archive(&owner, &zip(&valid_files), true, None)
        .await
        .expect(200);
    let updated = owner.get(&format!("/api/v1/skus/{id}")).await.expect(200);
    assert_eq!(updated["width_cm"], 12.5);
}

#[actix_web::test]
async fn curated_reuses_python_unicode_group_and_updates_team_once() {
    use crate::support::factories::curated_archive::zip;
    use uuid::Uuid;

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let first = create(&app, &owner, "UNICODE-A", "50", None).await;
    let second = create(&app, &owner, "UNICODE-B", "50", None).await;
    let team = app.team_id();
    // CPython 3.11 Unicode 14 leaves U+A7CB unchanged. Rust lowercase can use a newer table.
    let title = "\u{a7cb} Table";
    let legacy = Uuid::new_v5(&team, "curated-catalogue:\u{a7cb} table".as_bytes()).to_string();
    crate::support::factories::rows::insert(
        &app,
        "product_groups",
        json!({
            "id":legacy, "title":"Stored Unicode group", "options":{}, "storefront_published":true
        }),
    );
    let mut files = Vec::new();
    let mut skus = Vec::new();
    for (index, (id, code)) in [(&first, "UNICODE-A"), (&second, "UNICODE-B")]
        .into_iter()
        .enumerate()
    {
        let gallery: Vec<_> = (0..3)
            .map(|slot| {
                let data = photo(30 + (index * 3 + slot) as u8 * 10);
                let filename = format!("{code}-{slot}.jpg");
                let hash = sha256(&data);
                files.push((filename.clone(), data));
                json!({"filename":filename,"sha256":hash})
            })
            .collect();
        skus.push(json!({"sku_id":id,"our_ref":code,"name":code,"gallery":gallery}));
    }
    files.push((
        "manifest.json".to_owned(),
        serde_json::to_vec(&json!({
            "schema_version":1,"skus":skus,"groups":[{"title":title,"variants":[
                {"sku_id":first,"options":{"Colour":"A"}},
                {"sku_id":second,"options":{"Colour":"B"}}
            ]}]
        }))
        .unwrap(),
    ));
    let archive = zip(&files);
    let reset_timestamp = || {
        app.sql(
            "UPDATE teams SET updated_at = '2000-01-01' WHERE id = $1::uuid",
            &[&team.to_string()],
        );
    };
    let timestamp_is_old = || {
        app.value(
            "SELECT to_jsonb(updated_at = '2000-01-01') AS value FROM teams WHERE id = $1::uuid",
            &[&team.to_string()],
        )
    };
    reset_timestamp();
    upload_archive(&owner, &archive, true, None)
        .await
        .expect(200);
    assert_eq!(column(&app, "product_groups", "title", &legacy), title);
    assert_eq!(timestamp_is_old(), false);
    reset_timestamp();
    upload_archive(&owner, &archive, true, None)
        .await
        .expect(200);
    assert_eq!(timestamp_is_old(), true);
    assert_eq!(app.value("SELECT to_jsonb(count(*)) AS value FROM product_group_variants WHERE product_group_id = $1::uuid", &[&legacy]), 2);
}

#[actix_web::test]
async fn curated_validates_duplicate_archive_parts_before_staging() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let product = create(&app, &owner, "DUPLICATE-ARCHIVE", "50", None).await;
    let photos = [photo(37), photo(54), photo(71)];
    let bytes = catalogue(&[(&product, "DUPLICATE-ARCHIVE", &photos)]).build();
    let part = ("archive", "review.zip", "application/zip", bytes.as_slice());
    let path = "/api/v1/skus/curated-catalogue";
    let duplicate = owner
        .request(Method::POST, path)
        .multipart(&[("dry_run", "false")], &[part, part])
        .send()
        .await
        .expect(400);
    assert_eq!(
        duplicate["detail"],
        "Too many files. Maximum number of files is 1."
    );
    let mut body = b"--review\r\nContent-Disposition: form-data; name=\"dry_run\"\r\n\r\nfalse\r\n--review\r\nContent-Disposition: form-data; name=\"archive\"; filename=\"review.zip\"\r\n\r\n".to_vec();
    body.extend(&bytes);
    body.extend(b"\r\n--review\r\nContent-Disposition: form-data; name=\"archive\"\r\n\r\nlate text\r\n--review--\r\n");
    let late = owner
        .request(Method::POST, path)
        .bytes("multipart/form-data; boundary=review", body)
        .send()
        .await
        .expect(400);
    assert_eq!(
        late["detail"],
        "Provide an archive file and a true or false dry_run value"
    );
    let empty = owner
        .request(Method::POST, path)
        .bytes(
            "multipart/form-data; boundary=review",
            b"--review--\r\n".to_vec(),
        )
        .send()
        .await
        .expect(400);
    assert_eq!(
        empty["detail"],
        "Provide an archive file and a true or false dry_run value"
    );
    assert_eq!(stored_jpegs(&app, "curated"), 0);
    assert_eq!(
        column(&app, "skus", "storefront_catalogue_selected", &product),
        "false"
    );
}

#[actix_web::test]
async fn curated_photo_change_invalidates_outstanding_archive_preview() {
    use firstout_backend::application::sku_archive;

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let code = "ARCHIVE-PHOTO-VERSION";
    let id = create(&app, &owner, code, "50", None).await;
    let impact = || app.tx(|tx| sku_archive::impact(tx, id.parse().unwrap(), true));
    let before = impact();
    assert_eq!(before.reason, None);

    let setting = photo(108);
    let package = extra_photos(&[(&id, code, &[("setting", &setting)])]);
    app.fakes().clock.advance(chrono::TimeDelta::seconds(1));
    upload_archive(&owner, &package, true, Some("photos"))
        .await
        .expect(200);
    assert_image(&staff_photo(&owner, &id, 1).await, &setting);

    let after = impact();
    assert_eq!(after.reason, None);
    assert_eq!(after.warnings, before.warnings);
    assert_ne!(after.fingerprint, before.fingerprint);
}
