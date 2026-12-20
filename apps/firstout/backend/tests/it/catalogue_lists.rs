//! Managed catalogue lists: categories (with sub-categories) and materials.

use std::collections::BTreeSet;

use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, TestApp,
    clerk::Token,
    factories::{
        catalogue::shop_section,
        rows::{column, create, insert},
    },
    row,
};

const FAMILIES: [&str; 8] = [
    "fabric", "leather", "wood", "stone", "metal", "glass", "woven", "other",
];

/// Python's `DEFAULT_MATERIALS`: what every new business starts with.
const DEFAULT_MATERIALS: [(&str, &str); 18] = [
    ("Bouclé", "fabric"),
    ("Velvet", "fabric"),
    ("Linen", "fabric"),
    ("Wool", "fabric"),
    ("Leather", "leather"),
    ("Oak", "wood"),
    ("Ash", "wood"),
    ("Teak", "wood"),
    ("Beech", "wood"),
    ("Walnut", "wood"),
    ("Pine", "wood"),
    ("Travertine", "stone"),
    ("Marble", "stone"),
    ("Brass", "metal"),
    ("Steel", "metal"),
    ("Aluminium", "metal"),
    ("Glass", "glass"),
    ("Rattan", "woven"),
];

/// The names in Python's `CATEGORY_MAPS`.
const DEFAULT_CATEGORIES: [&str; 7] = [
    "Seating", "Tables", "Storage", "Decor", "Bedroom", "Dining", "Outdoor",
];

async fn category(client: &Client, body: Value) -> Value {
    client.post("/api/v1/categories", body).await.expect(201)
}

async fn material(client: &Client, name: &str, family: &str) -> Value {
    let body = json!({"name": name, "family": family});
    client.post("/api/v1/materials", body).await.expect(201)
}

async fn change(client: &Client, list: &str, record: &Value, body: Value) -> Value {
    client.patch(&path(list, record), body).await.expect(200)
}

/// The refusal's `detail`, after checking the status.
#[track_caller]
fn refused(response: &crate::support::Response, status: u16) -> String {
    assert_eq!(response.status(), status, "{}", response.text());
    response.detail()
}

fn path(list: &str, record: &Value) -> String {
    format!("/api/v1/{list}/{}", record["id"].as_str().unwrap())
}

/// A SKU written as a row, as Python's `_sku` does. `fields` are columns of `skus`.
fn sku(app: &TestApp, our_ref: &str, fields: Value) -> String {
    let mut row = json!({
        "our_ref": our_ref,
        "our_barcode": our_ref,
        "name": format!("List test {our_ref}"),
        "design": format!("Design {our_ref}"),
        "fabric": "-",
        "retail_ex_vat": 100,
    });
    row.as_object_mut()
        .unwrap()
        .extend(fields.as_object().unwrap().clone());
    insert(app, "skus", row)
}

fn of_sku(app: &TestApp, name: &str, sku_id: &str) -> Value {
    column(app, "skus", name, sku_id)
}

async fn tree(client: &Client, lifecycle: &str) -> Value {
    client
        .get(&format!("/api/v1/categories?lifecycle={lifecycle}"))
        .await
        .expect(200)
}

#[track_caller]
fn find<'a>(tree: &'a Value, category: &Value) -> &'a Value {
    let level = |list: &'a Value| list.as_array().unwrap().iter();
    level(&tree["categories"])
        .flat_map(|top| std::iter::once(top).chain(level(&top["subcategories"])))
        .find(|node| node["id"] == category["id"])
        .unwrap_or_else(|| panic!("{} not in tree", category["id"]))
}

#[actix_web::test]
async fn test_tree_shape_counts_accounts_and_shop_sections() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    // "Seating" is mapped by the seeded ledger map (sales 4010); "Lighting" is not.
    let seating = category(
        &owner,
        json!({"name": "Seating", "shop_category": "sofas-armchairs"}),
    )
    .await;
    let lighting = category(&owner, json!({"name": "Lighting"})).await;
    let lounge = category(
        &owner,
        json!({"name": "Lounge chairs", "parent_id": seating["id"]}),
    )
    .await;
    let in_seating = |extra: Value| {
        let mut fields = json!({"category": "Seating", "category_id": seating["id"]});
        fields
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        fields
    };
    sku(&app, "LIST-1", in_seating(json!({})));
    sku(
        &app,
        "LIST-2",
        in_seating(json!({"subcategory_id": lounge["id"]})),
    );
    sku(&app, "LIST-3", in_seating(json!({"is_archived": true})));

    let tree = tree(&owner, "active").await;
    let node = find(&tree, &seating);
    assert_eq!(node["sku_count"], 2); // the archived SKU is not counted
    assert_eq!(node.get("parent_id"), Some(&Value::Null));
    assert_eq!(node["shop_category"], "sofas-armchairs");
    assert_eq!(node["sales_account"]["code"], "4010");
    assert!(!node["sales_account"]["name"].as_str().unwrap().is_empty());
    let children = node["subcategories"].as_array().unwrap();
    assert_eq!(children.len(), 1);
    let sub = &children[0];
    assert_eq!(sub["name"], "Lounge chairs");
    assert_eq!(sub["sku_count"], 1);
    assert_eq!(sub["parent_id"], seating["id"]);
    assert_eq!(sub.get("shop_category"), Some(&Value::Null));
    assert_eq!(sub["subcategories"], json!([]));
    // A sub-category posts with its parent.
    assert_eq!(sub["sales_account"], node["sales_account"]);
    assert_eq!(
        find(&tree, &lighting).get("sales_account"),
        Some(&Value::Null)
    );
    let sections = tree["shop_sections"].as_array().unwrap();
    let slugs: BTreeSet<_> = sections
        .iter()
        .map(|section| section["slug"].as_str().unwrap())
        .collect();
    assert_eq!(
        slugs,
        BTreeSet::from([
            "sofas-armchairs",
            "dining-room",
            "bedroom",
            "coffee-console-tables"
        ])
    );
    assert!(
        sections
            .iter()
            .all(|section| !section["label"].as_str().unwrap().is_empty())
    );
}

// Categories.

#[actix_web::test]
async fn test_create_sub_category_refusals() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let top = category(&owner, json!({"name": "Tables"})).await;
    let sub = category(
        &owner,
        json!({"name": "Side tables", "parent_id": top["id"]}),
    )
    .await;
    let post = |body: Value| owner.post("/api/v1/categories", body);

    let grandchild = post(json!({"name": "Nested", "parent_id": sub["id"]})).await;
    let detail = refused(&grandchild, 409);
    assert!(
        detail.contains("sub-categories cannot have their own"),
        "{detail}"
    );

    let missing = post(json!({"name": "Orphan", "parent_id": Uuid::new_v4()})).await;
    refused(&missing, 404);

    let archived = category(&owner, json!({"name": "Old range"})).await;
    owner
        .patch(&path("categories", &archived), json!({"is_archived": true}))
        .await;
    let under_archived = post(json!({"name": "Child", "parent_id": archived["id"]})).await;
    let detail = refused(&under_archived, 409);
    assert!(detail.contains("archived"), "{detail}");
}

#[actix_web::test]
async fn test_duplicate_names_are_case_and_accent_insensitive_per_level() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let top = category(&owner, json!({"name": "Décor"})).await;
    for name in ["décor", "DECOR", " Decor "] {
        let duplicate = owner
            .post("/api/v1/categories", json!({"name": name}))
            .await;
        let detail = refused(&duplicate, 409);
        assert!(detail.contains("already called"), "{name}: {detail}");
    }
    let other = category(&owner, json!({"name": "Lamps"})).await;
    // The same sub-category name may exist under two different categories, but not twice.
    category(&owner, json!({"name": "Small", "parent_id": top["id"]})).await;
    category(&owner, json!({"name": "Small", "parent_id": other["id"]})).await;
    let again = json!({"name": "SMALL", "parent_id": top["id"]});
    refused(&owner.post("/api/v1/categories", again).await, 409);
    // A sub-category name does not block a top-level name.
    category(&owner, json!({"name": "Small"})).await;
    let rename = owner
        .patch(&path("categories", &other), json!({"name": "Decor"}))
        .await;
    let detail = refused(&rename, 409);
    assert!(detail.contains("already called"), "{detail}");
}

#[actix_web::test]
async fn test_rename_cascades_to_skus_and_ledger_map() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let seating = category(&owner, json!({"name": "Seating"})).await;
    let active = sku(
        &app,
        "LIST-R1",
        json!({"category": "Seating", "category_id": seating["id"]}),
    );
    let archived = sku(
        &app,
        "LIST-R2",
        json!({"category": "Seating", "category_id": seating["id"], "is_archived": true}),
    );
    let stamps = || [&active, &archived].map(|id| of_sku(&app, "updated_at", id));
    let before = stamps();

    let renamed = change(
        &owner,
        "categories",
        &seating,
        json!({"name": "Lounge seating"}),
    )
    .await;
    assert_eq!(renamed["name"], "Lounge seating");
    assert_eq!(renamed["sales_account"]["code"], "4010");

    for id in [&active, &archived] {
        assert_eq!(of_sku(&app, "category", id), "Lounge seating");
    }
    // The shop feed does not carry the category name; a rename must not touch revisions.
    assert_eq!(stamps(), before);
    let maps = app.rows("SELECT category FROM category_account_maps", &[]);
    assert!(maps.contains(&json!({"category": "Lounge seating"})));
    assert!(!maps.contains(&json!({"category": "Seating"})));
    // The lookup a sale posts with: the map row named like the SKU's category, in any case.
    let sales_code = app.value(
        "SELECT to_jsonb(m.sales_code) AS value FROM skus s
         JOIN category_account_maps m ON m.team_id = s.team_id AND lower(m.category) = lower(trim(s.category))
         WHERE s.id = $1::uuid",
        &[&active],
    );
    assert_eq!(sales_code, "4010");
}

#[actix_web::test]
async fn test_rename_refused_when_ledger_map_name_is_taken() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    // "Storage" has a seeded ledger map but no category row here.
    let seating = category(&owner, json!({"name": "Seating"})).await;
    let id = sku(
        &app,
        "LIST-R3",
        json!({"category": "Seating", "category_id": seating["id"]}),
    );
    let taken = owner
        .patch(&path("categories", &seating), json!({"name": "Storage"}))
        .await;
    let detail = refused(&taken, 409);
    assert!(
        detail.contains("Category posting already has an entry"),
        "{detail}"
    );
    assert_eq!(of_sku(&app, "category", &id), "Seating"); // rolled back with the refusal
}

#[actix_web::test]
async fn test_rename_case_only_keeps_ledger_map() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let seating = category(&owner, json!({"name": "Seating"})).await;
    let renamed = change(&owner, "categories", &seating, json!({"name": "SEATING"})).await;
    assert_eq!(renamed["sales_account"]["code"], "4010");
}

#[actix_web::test]
async fn test_archive_restore_and_refusals() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let top = category(&owner, json!({"name": "Bedroom"})).await;
    let sub = category(
        &owner,
        json!({"name": "Headboards", "parent_id": top["id"]}),
    )
    .await;
    let spare = category(&owner, json!({"name": "Spare", "parent_id": top["id"]})).await;
    let id = sku(
        &app,
        "LIST-A1",
        json!({"category": "Bedroom", "category_id": top["id"], "subcategory_id": sub["id"]}),
    );
    let patch =
        async |record: &Value, body: Value| owner.patch(&path("categories", record), body).await;
    let archive = json!({"is_archived": true});
    let restore = json!({"is_archived": false});

    let detail = refused(&patch(&sub, archive.clone()).await, 409);
    assert!(
        detail.starts_with(
            "1 active SKU uses this sub-category. Move it to another sub-category first."
        ),
        "{detail}"
    );
    let detail = refused(&patch(&top, archive.clone()).await, 409);
    assert!(detail.contains("1 active SKU"), "{detail}");

    // Archived SKUs keep the category and do not block archiving.
    app.sql(
        "UPDATE skus SET is_archived = true WHERE id = $1::uuid",
        &[&id],
    );
    let archived = patch(&top, archive).await.expect(200);
    assert_eq!(archived["is_archived"], true);
    assert!(
        archived["subcategories"]
            .as_array()
            .unwrap()
            .iter()
            .all(|child| child["is_archived"] == true)
    );

    let active = tree(&owner, "active").await;
    assert!(
        active["categories"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["id"] != top["id"])
    );
    assert_eq!(
        find(&tree(&owner, "archived").await, &spare)["is_archived"],
        true
    );
    assert_eq!(find(&tree(&owner, "all").await, &top)["is_archived"], true);

    // A sub-category cannot come back before its category.
    let detail = refused(&patch(&spare, restore.clone()).await, 409);
    assert!(detail.contains("Restore it first"), "{detail}");

    // Restoring re-checks the name: a new "Bedroom" took it meanwhile.
    category(&owner, json!({"name": "BEDROOM"})).await;
    let detail = refused(&patch(&top, restore.clone()).await, 409);
    assert!(detail.contains("already called"), "{detail}");
    let restored = patch(
        &top,
        json!({"is_archived": false, "name": "Bedroom classic"}),
    )
    .await
    .expect(200);
    assert_eq!(restored["is_archived"], false);
    assert_eq!(restored["name"], "Bedroom classic");
    patch(&spare, restore).await.expect(200);
}

#[actix_web::test]
async fn test_category_cannot_move() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let first = category(&owner, json!({"name": "Dining"})).await;
    let second = category(&owner, json!({"name": "Outdoor"})).await;
    let sub = category(&owner, json!({"name": "Benches", "parent_id": first["id"]})).await;
    for (target, body) in [
        (&sub, json!({"parent_id": second["id"]})),
        (&sub, json!({"parent_id": null})),
        (&second, json!({"parent_id": first["id"]})),
    ] {
        let detail = refused(&owner.patch(&path("categories", target), body).await, 409);
        assert!(detail.contains("cannot move"), "{detail}");
    }
    let same = json!({"parent_id": first["id"], "name": "Bench seats"});
    assert_eq!(
        change(&owner, "categories", &sub, same).await["name"],
        "Bench seats"
    );
}

#[actix_web::test]
async fn test_shop_category_set_clear_and_validation() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let top = category(&owner, json!({"name": "Sofas"})).await;
    let sub = category(
        &owner,
        json!({"name": "Corner sofas", "parent_id": top["id"]}),
    )
    .await;
    let id = sku(
        &app,
        "LIST-S1",
        // The API and the test database can run on different clocks.
        json!({
            "category": "Sofas",
            "category_id": top["id"],
            "created_at": "2020-01-01T00:00:00",
            "updated_at": "2020-01-01T00:00:00",
        }),
    );
    let revision = || of_sku(&app, "updated_at", &id).as_str().unwrap().to_owned();
    let before = revision();

    let unknown = owner
        .patch(
            &path("categories", &top),
            json!({"shop_category": "kitchens"}),
        )
        .await
        .expect(422);
    assert_eq!(
        unknown,
        json!({
            "detail": [{
                "type": "value_error",
                "loc": ["body", "shop_category"],
                "msg": "Unknown shop section 'kitchens'.",
                "input": null,
            }]
        })
    );
    let on_sub = owner
        .patch(
            &path("categories", &sub),
            json!({"shop_category": "sofas-armchairs"}),
        )
        .await
        .expect(422);
    assert_eq!(on_sub["detail"][0]["loc"], json!(["body", "shop_category"]));
    assert_eq!(
        on_sub["detail"][0]["msg"],
        "Only a top-level category can have a shop section."
    );
    let on_new_sub = owner
        .post(
            "/api/v1/categories",
            json!({"name": "Daybeds", "parent_id": top["id"], "shop_category": "bedroom"}),
        )
        .await
        .expect(422);
    assert_eq!(
        on_new_sub["detail"][0]["loc"],
        json!(["body", "shop_category"])
    );

    let section = json!({"shop_category": "sofas-armchairs"});
    let set = change(&owner, "categories", &top, section).await;
    assert_eq!(set["shop_category"], "sofas-armchairs");
    assert!(revision() > before); // the shop feed sees the new section

    let untouched = change(&owner, "categories", &top, json!({"name": "Sofas"})).await;
    assert_eq!(untouched["shop_category"], "sofas-armchairs");
    let cleared = change(&owner, "categories", &top, json!({"shop_category": null})).await;
    assert_eq!(cleared.get("shop_category"), Some(&Value::Null));
}

// Materials.

#[actix_web::test]
async fn test_material_create_rename_family_archive_restore() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let boucle = material(&owner, "Bouclé", "fabric").await;
    assert_eq!(boucle["family"], "fabric");
    assert_eq!(boucle["is_archived"], false);
    assert_eq!(boucle["sku_count"], 0);

    let post = |name: &str, family: &str| {
        owner.post("/api/v1/materials", json!({"name": name, "family": family}))
    };
    for name in ["Boucle", "BOUCLÉ"] {
        let detail = refused(&post(name, "fabric").await, 409);
        assert!(detail.contains("already called"), "{name}: {detail}");
    }
    refused(&post("Cork", "x").await, 422);

    let oak = material(&owner, "Oak", "wood").await;
    let main = sku(&app, "LIST-M1", json!({"main_material_id": boucle["id"]}));
    let other = sku(&app, "LIST-M2", json!({"main_material_id": oak["id"]}));
    sku(
        &app,
        "LIST-M3",
        json!({"main_material_id": boucle["id"], "is_archived": true}),
    );
    // Main and other on the same SKU count once.
    for id in [&other, &main] {
        insert(
            &app,
            "sku_materials",
            json!({"sku_id": id, "material_id": boucle["id"], "position": 0}),
        );
    }

    let listed = owner.get("/api/v1/materials").await.expect(200);
    let count_of =
        |record: &Value| row(&listed, "id", record["id"].as_str().unwrap())["sku_count"].clone();
    assert_eq!(count_of(&boucle), 2);
    assert_eq!(count_of(&oak), 1);
    let order: Vec<_> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            FAMILIES
                .iter()
                .position(|family| row["family"] == *family)
                .unwrap()
        })
        .collect();
    assert!(order.is_sorted(), "{listed}");

    let body = json!({"name": "Smoked oak", "family": "other"});
    let renamed = change(&owner, "materials", &oak, body).await;
    assert_eq!(renamed["name"], "Smoked oak");
    assert_eq!(renamed["family"], "other");
    let taken = owner
        .patch(&path("materials", &oak), json!({"name": "boucle"}))
        .await;
    refused(&taken, 409);

    let archive = json!({"is_archived": true});
    let archived = change(&owner, "materials", &boucle, archive.clone()).await;
    assert_eq!(archived["is_archived"], true);
    assert_eq!(archived["sku_count"], 2);
    assert_eq!(of_sku(&app, "main_material_id", &main), boucle["id"]); // SKUs keep it
    let active = owner.get("/api/v1/materials").await.expect(200);
    assert!(
        active
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["id"] != boucle["id"])
    );
    let archived = owner
        .get("/api/v1/materials?lifecycle=archived")
        .await
        .expect(200);
    assert_eq!(archived.as_array().unwrap().len(), 1);
    assert_eq!(archived[0]["id"], boucle["id"]);

    // The name is free while archived; restoring re-checks it.
    let replacement = material(&owner, "Boucle", "fabric").await;
    let restore = json!({"is_archived": false});
    let blocked = owner
        .patch(&path("materials", &boucle), restore.clone())
        .await;
    refused(&blocked, 409);
    owner.patch(&path("materials", &replacement), archive).await;
    let restored = change(&owner, "materials", &boucle, restore).await;
    assert_eq!(restored["is_archived"], false);
    let unknown = format!("/api/v1/materials/{}", Uuid::new_v4());
    refused(&owner.patch(&unknown, json!({"name": "X"})).await, 404);
}

// New businesses.

#[actix_web::test]
async fn test_tenant_signup_seeds_default_lists() {
    let app = TestApp::with_config(|config| {
        config.tenant_signup_enabled = true;
        config.public_app_url = "https://app.firstout.co.za".into();
        config.clerk_secret_key = String::new();
    })
    .await;
    {
        let mut clerk = app.fakes().clerk.records();
        clerk.next_id = "org_new_business".into();
        clerk.users.insert(
            "user_new".into(),
            json!({
                "id": "user_new",
                "first_name": "New",
                "last_name": "Owner",
                "primary_email_address_id": "em_verified",
                "email_addresses": [{
                    "id": "em_verified",
                    "email_address": "new-business-owner@example.com",
                    "verification": {"status": "verified"},
                }],
            }),
        );
    }
    let newcomer = app.anonymous().with_bearer(&Token::new("user_new").sign());
    let business = json!({"name": "Lists business", "slug": "lists-business"});
    let team_id = create(&newcomer, "tenant-signup", business).await;

    let categories = app.rows(
        "SELECT name, parent_id, is_archived, shop_category FROM sku_categories WHERE team_id = $1::uuid",
        &[&team_id],
    );
    let names: BTreeSet<_> = categories
        .iter()
        .map(|row| row["name"].as_str().unwrap())
        .collect();
    assert_eq!(categories.len(), DEFAULT_CATEGORIES.len());
    assert_eq!(names, BTreeSet::from(DEFAULT_CATEGORIES));
    for row in &categories {
        assert_eq!(row["parent_id"], Value::Null);
        assert_eq!(row["is_archived"], false);
        let section = shop_section(row["name"].as_str().unwrap());
        assert_eq!(row["shop_category"], json!(section), "{row}");
    }
    let materials = app.rows(
        "SELECT name, family FROM materials WHERE team_id = $1::uuid",
        &[&team_id],
    );
    let pairs: BTreeSet<_> = materials
        .iter()
        .map(|row| {
            (
                row["name"].as_str().unwrap(),
                row["family"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(materials.len(), DEFAULT_MATERIALS.len());
    assert_eq!(pairs, BTreeSet::from(DEFAULT_MATERIALS));
}

// The business filter, independent of row-level security.

/// Every query on these lists names the business itself (`app/crud/catalogue_list.py`:
/// "filtered by the current team as well as by RLS"). Python's test database has no
/// policies, so this takes them away from the tables involved.
#[actix_web::test]
async fn test_queries_filter_by_team_without_rls() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    for table in [
        "sku_categories",
        "materials",
        "accounts",
        "category_account_maps",
        "skus",
    ] {
        app.sql(
            &format!("ALTER TABLE {table} DISABLE ROW LEVEL SECURITY"),
            &[],
        );
    }
    let other = app.add_team("lists-other-company").to_string();
    let foreign_top = insert(
        &app,
        "sku_categories",
        json!({"team_id": other, "name": "Lighting"}),
    );
    let foreign_material = insert(
        &app,
        "materials",
        json!({"team_id": other, "name": "Cork", "family": "other"}),
    );
    // Same code as our seeded 4010, and a map for a name only we use as a category.
    for (code, name) in [("4010", "Other company sales"), ("4999", "Other lighting")] {
        insert(
            &app,
            "accounts",
            json!({"team_id": other, "code": code, "name": name, "type": "income"}),
        );
    }
    let foreign_map = insert(
        &app,
        "category_account_maps",
        json!({"team_id": other, "category": "Lighting", "sales_code": "4999", "cogs_code": "4999",
               "stock_adj_code": "4999", "count_var_code": "4999"}),
    );
    insert(
        &app,
        "sku_categories",
        json!({"team_id": other, "name": "Pendants", "parent_id": foreign_top}),
    );
    let foreign_sku = sku(
        &app,
        "LIST-OTHER",
        json!({"team_id": other, "category": "Lighting", "category_id": foreign_top,
               "main_material_id": foreign_material}),
    );

    // Duplicate-name checks see only this business: the other company's names are free here.
    let lighting = category(&owner, json!({"name": "Lighting"})).await;
    let cork = material(&owner, "Cork", "other").await;
    let seating = category(&owner, json!({"name": "Seating"})).await;

    let all = tree(&owner, "all").await;
    assert!(!all.to_string().contains(&foreign_top));
    let node = find(&all, &lighting);
    // The other company's "Lighting" map is not ours.
    assert_eq!(node.get("sales_account"), Some(&Value::Null));
    assert_eq!(node["sku_count"], 0);
    assert_eq!(node["subcategories"], json!([]));
    let account = &find(&all, &seating)["sales_account"]["name"];
    assert!(account.is_string() && account != "Other company sales");
    let materials = owner
        .get("/api/v1/materials?lifecycle=all")
        .await
        .expect(200);
    assert!(!materials.to_string().contains(&foreign_material));
    assert_eq!(
        row(&materials, "id", cork["id"].as_str().unwrap())["sku_count"],
        0
    );

    // Get-by-id (behind every PATCH and the parent lookup) cannot reach the other company.
    for path in [
        format!("/api/v1/categories/{foreign_top}"),
        format!("/api/v1/materials/{foreign_material}"),
    ] {
        refused(
            &owner.patch(&path, json!({"name": "Taken over"})).await,
            404,
        );
    }
    let child = json!({"name": "Child", "parent_id": foreign_top});
    refused(&owner.post("/api/v1/categories", child).await, 404);

    // Rename and archive cascades touch only this business's SKUs and ledger map.
    change(&owner, "categories", &lighting, json!({"name": "Lamps"})).await;
    assert_eq!(of_sku(&app, "category", &foreign_sku), "Lighting");
    assert_eq!(
        column(&app, "category_account_maps", "category", &foreign_map),
        "Lighting"
    );
    change(
        &owner,
        "categories",
        &lighting,
        json!({"is_archived": true}),
    )
    .await;
    assert_eq!(
        column(&app, "sku_categories", "is_archived", &foreign_top),
        "false"
    );
}

// Renaming a material keeps finish labels true.

#[actix_web::test]
async fn test_material_rename_rebuilds_finish_labels() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let oak = material(&owner, "Oak", "wood").await;
    let derived = sku(
        &app,
        "LIST-F1",
        json!({"colour_name": "Natural", "main_material_id": oak["id"], "design": "Arc", "fabric": "Natural Oak"}),
    );
    let archived = sku(
        &app,
        "LIST-F2",
        json!({"main_material_id": oak["id"], "is_archived": true, "design": "Arc", "fabric": "Oak"}),
    );
    // Never derived: left alone.
    let legacy = sku(
        &app,
        "LIST-F3",
        json!({"main_material_id": oak["id"], "fabric": "Hathaway veneer"}),
    );
    // Another business's SKU with its own "Oak" material keeps its label.
    let other = app.add_team("lists-finish-other").to_string();
    let other_oak = insert(
        &app,
        "materials",
        json!({"team_id": other, "name": "Oak", "family": "wood"}),
    );
    let foreign = sku(
        &app,
        "LIST-F-OTHER",
        json!({"team_id": other, "design": "Arc", "fabric": "Natural Oak",
               "colour_name": "Natural", "main_material_id": other_oak}),
    );
    let stamps = || [&derived, &archived].map(|id| of_sku(&app, "updated_at", id));
    let before = stamps();

    change(&owner, "materials", &oak, json!({"name": "White oak"})).await;
    assert_eq!(of_sku(&app, "fabric", &derived), "Natural White oak");
    assert_eq!(of_sku(&app, "fabric", &archived), "White oak");
    assert_eq!(of_sku(&app, "fabric", &legacy), "Hathaway veneer");
    assert_eq!(of_sku(&app, "fabric", &foreign), "Natural Oak");
    // The shop feed sends neither the label nor material names: revisions stay.
    assert_eq!(stamps(), before);

    // A second SKU with the same design, colour and material is now refused.
    let duplicate = owner
        .post(
            "/api/v1/skus",
            json!({
                "our_ref": "LIST-F4",
                "our_barcode": "LIST-F4",
                "name": "Arc chair",
                "design": "Arc",
                "colour_name": "Natural",
                "main_material_id": oak["id"],
                "retail_ex_vat": "100.00",
            }),
        )
        .await;
    refused(&duplicate, 409);
    assert!(
        duplicate
            .text()
            .contains("Another SKU already has this design, colour and material."),
        "{}",
        duplicate.text()
    );
}

#[actix_web::test]
async fn test_material_rename_that_would_collide_is_refused() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let oak = material(&owner, "Oak", "wood").await;
    let ash = material(&owner, "Ash", "wood").await;
    let on_oak = sku(
        &app,
        "LIST-C1",
        json!({"colour_name": "Natural", "main_material_id": oak["id"], "design": "Arc", "fabric": "Natural Oak"}),
    );
    // A hand-typed label equal to what renaming Oak to "Walnut" would produce for LIST-C1.
    sku(
        &app,
        "LIST-C2",
        json!({"main_material_id": ash["id"], "design": "Arc", "fabric": "Natural Walnut"}),
    );

    let collides = owner
        .patch(&path("materials", &oak), json!({"name": "Walnut"}))
        .await;
    assert_eq!(
        refused(&collides, 409),
        "Renaming to 'Walnut' would give SKUs the same design, colour and material: \
         LIST-C1 and LIST-C2. Change one of them first."
    );
    assert_eq!(of_sku(&app, "fabric", &on_oak), "Natural Oak");
    let listed = owner.get("/api/v1/materials").await.expect(200);
    let names: Vec<_> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["name"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"Oak") && !names.contains(&"Walnut"),
        "{names:?}"
    );
}
