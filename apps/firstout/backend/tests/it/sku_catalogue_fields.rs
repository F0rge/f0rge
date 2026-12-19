//! SKU categories, materials, colour name, finish label and selling/reorder rules,
//! on every path that writes a SKU.

use std::collections::BTreeMap;

use actix_web::http::Method;
use firstout_backend::application::startup;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, Response, TestApp,
    factories::{
        catalogue::{ensure_category, ensure_material},
        curated_archive::{catalogue, upload_archive},
        photos::jpeg,
        purchasing::create_supplier,
        rows::{insert, pick},
        skus::{archive_row, id, sku_path},
    },
    row,
};

const SKUS: &str = "/api/v1/skus";

/// IDs of the categories and materials Python's `lists` fixture makes.
struct Lists {
    sofas: String,
    dining: String,
    corner: String,
    chairs: String,
    boucle: String,
    oak: String,
    brass: String,
}

async fn app_with_lists() -> (TestApp, Client, Lists) {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sofas = ensure_category(&app, "Sofas");
    let dining = ensure_category(&app, "Dining room");
    let sub = |name: &str, parent: &str| {
        insert(
            &app,
            "sku_categories",
            json!({"name": name, "parent_id": parent}),
        )
    };
    let lists = Lists {
        corner: sub("Corner sofas", &sofas),
        chairs: sub("Chairs", &dining),
        boucle: ensure_material(&app, "Bouclé", "fabric"),
        oak: ensure_material(&app, "Oak", "wood"),
        brass: ensure_material(&app, "Brass", "metal"),
        sofas,
        dining,
    };
    (app, owner, lists)
}

/// Python's `_payload`: `extra` adds or overrides fields. No fabric.
fn payload(our_ref: &str, extra: Value) -> Value {
    let mut body = json!({
        "our_ref": our_ref,
        "name": format!("Item {our_ref}"),
        "design": format!("Design {our_ref}"),
    });
    for (field, value) in extra.as_object().unwrap() {
        body[field] = value.clone();
    }
    body
}

async fn post(client: &Client, our_ref: &str, extra: Value) -> Response {
    client.post(SKUS, payload(our_ref, extra)).await
}

async fn create(client: &Client, our_ref: &str, extra: Value) -> Value {
    post(client, our_ref, extra).await.expect(201)
}

/// The messages of a 422 by field.
#[track_caller]
fn errors(response: &Response) -> BTreeMap<String, String> {
    let body = response.expect(422);
    let part = |part: &Value| match part {
        Value::String(name) => name.clone(),
        number => number.to_string(),
    };
    let details = body["detail"].as_array().unwrap();
    let fields = details.iter().map(|detail| {
        let loc = detail["loc"].as_array().unwrap()[1..].iter().map(part);
        let field = loc.collect::<Vec<_>>().join(".");
        (field, detail["msg"].as_str().unwrap().to_owned())
    });
    fields.collect()
}

#[track_caller]
fn assert_only_error(response: &Response, field: &str, message: &str) {
    let expected = BTreeMap::from([(field.to_owned(), message.to_owned())]);
    assert_eq!(errors(response), expected);
}

#[track_caller]
fn assert_names(response: &Response, field: &str) {
    let errors = errors(response);
    assert!(errors.contains_key(field), "no {field} in {errors:?}");
}

fn names(materials: &Value) -> Vec<&str> {
    let materials = materials.as_array().unwrap();
    materials
        .iter()
        .map(|material| material["name"].as_str().unwrap())
        .collect()
}

#[actix_web::test]
async fn test_create_with_lists_returns_names_and_derived_label() {
    let (_app, owner, lists) = app_with_lists().await;
    let sku = create(
        &owner,
        "CF-1",
        json!({
            "category_id": lists.sofas,
            "subcategory_id": lists.corner,
            "colour_name": "  Oat ",
            "main_material_id": lists.boucle,
            "other_material_ids": [lists.oak, lists.brass],
            "sell_multiple": 2,
            "reorder_min": 2,
            "order_up_to": 6,
            "do_not_reorder": true,
        }),
    )
    .await;
    assert_eq!(sku["category"], "Sofas");
    assert_eq!(sku["category_id"], lists.sofas);
    assert_eq!(sku["subcategory"], "Corner sofas");
    assert_eq!(sku["colour_name"], "Oat");
    assert_eq!(
        sku["main_material"],
        json!({"id": lists.boucle, "name": "Bouclé", "family": "fabric", "is_archived": false})
    );
    assert_eq!(names(&sku["other_materials"]), ["Oak", "Brass"]);
    assert_eq!(sku["other_material_ids"], json!([lists.oak, lists.brass]));
    assert_eq!(sku["fabric"], "Oat Bouclé");
    // The minimum follows the multiple when not sent.
    assert_eq!(
        pick(
            &sku,
            &[
                "sell_multiple",
                "min_sell_qty",
                "reorder_min",
                "order_up_to",
                "do_not_reorder"
            ]
        ),
        json!({
            "sell_multiple": 2,
            "min_sell_qty": 2,
            "reorder_min": 2,
            "order_up_to": 6,
            "do_not_reorder": true,
        })
    );

    // Reordering other materials replaces the list in place (no unique-key clash).
    let reordered = json!({"other_material_ids": [lists.brass, lists.oak]});
    let patched = owner.patch(&sku_path(&sku), reordered).await.expect(200);
    assert_eq!(names(&patched["other_materials"]), ["Brass", "Oak"]);
}

/// Changes a SKU and checks the label that follows.
async fn assert_label(owner: &Client, path: &str, change: Value, label: &str) {
    let changed = owner.patch(path, change.clone()).await.expect(200);
    assert_eq!(changed["fabric"], label, "{change}");
}

#[actix_web::test]
async fn test_finish_label_on_update() {
    let (_app, owner, lists) = app_with_lists().await;
    let sku = create(&owner, "CF-UPD", json!({"fabric": "Old label"})).await;
    let path = sku_path(&sku);
    assert_label(
        &owner,
        &path,
        json!({"fabric": "Newer label"}),
        "Newer label",
    )
    .await;
    assert_label(&owner, &path, json!({"colour_name": "Sage"}), "Sage").await;
    let oak = json!({"main_material_id": lists.oak});
    assert_label(&owner, &path, oak, "Sage Oak").await;
    // A stored colour or material wins over a sent fabric.
    assert_label(&owner, &path, json!({"fabric": "Typed"}), "Sage Oak").await;
    let clear = json!({"colour_name": "", "main_material_id": null});
    let cleared = owner.patch(&path, clear).await.expect(200);
    assert_eq!(cleared.get("colour_name"), Some(&Value::Null));
    assert_eq!(cleared["fabric"], "-");
}

#[actix_web::test]
async fn test_duplicate_design_colour_material_conflict() {
    const CLASH: &str = "Another SKU already has this design, colour and material.";
    let (_app, owner, lists) = app_with_lists().await;
    let first = json!({"design": "Arc", "colour_name": "Oat", "main_material_id": lists.boucle});
    create(&owner, "CF-DUP-1", first.clone()).await;
    let clash = post(&owner, "CF-DUP-2", first).await;
    assert_eq!(clash.expect(409)["detail"], CLASH);
    let sand = json!({"design": "Arc", "colour_name": "Sand"});
    let other = create(&owner, "CF-DUP-3", sand).await;
    let same = json!({"colour_name": "oat", "main_material_id": lists.boucle});
    let patched = owner.patch(&sku_path(&other), same).await;
    assert_eq!(patched.expect(409)["detail"], CLASH);
}

#[actix_web::test]
async fn test_category_rules_name_their_field() {
    let (_app, owner, lists) = app_with_lists().await;
    let corner = json!({"category_id": lists.sofas, "subcategory_id": lists.corner});
    let sku = create(&owner, "CF-CAT", corner.clone()).await;
    let path = sku_path(&sku);
    let wrong_parent = owner.patch(&path, json!({"subcategory_id": lists.chairs}));
    assert_names(&wrong_parent.await, "subcategory_id");
    let sub_as_category = owner.patch(&path, json!({"category_id": lists.corner}));
    assert_names(&sub_as_category.await, "category_id");
    let missing = owner.patch(&path, json!({"category_id": Uuid::new_v4()}));
    assert_only_error(&missing.await, "category_id", "Category not found");

    // Changing category clears a sub-category that no longer fits, and syncs the name.
    let moved = owner.patch(&path, json!({"category_id": lists.dining}));
    let moved = moved.await.expect(200);
    assert_eq!(moved["category"], "Dining room");
    assert_eq!(moved.get("subcategory_id"), Some(&Value::Null));
    let both = owner.patch(&path, corner).await.expect(200);
    assert_eq!(both["category"], "Sofas");
    assert_eq!(both["subcategory"], "Corner sofas");
    let cleared = owner.patch(&path, json!({"category_id": null}));
    let cleared = cleared.await.expect(200);
    assert_eq!(cleared.get("category"), Some(&Value::Null));
    assert_eq!(cleared.get("subcategory_id"), Some(&Value::Null));
}

#[actix_web::test]
async fn test_archived_lists_cannot_be_newly_assigned_but_stay() {
    let (app, owner, lists) = app_with_lists().await;
    let assigned = json!({"category_id": lists.sofas, "main_material_id": lists.oak});
    let sku = create(&owner, "CF-ARCH", assigned).await;
    let retired = json!({"name": "Retired", "is_archived": true});
    let retired = insert(&app, "sku_categories", retired);
    let cane = json!({"name": "Cane", "family": "woven", "is_archived": true});
    let cane = insert(&app, "materials", cane);
    let path = sku_path(&sku);
    let refused = owner
        .patch(
            &path,
            json!({
                "category_id": retired,
                "main_material_id": cane,
                "other_material_ids": [cane],
            }),
        )
        .await;
    let refused = errors(&refused);
    let fields: Vec<&str> = refused.keys().map(String::as_str).collect();
    assert_eq!(
        fields,
        ["category_id", "main_material_id", "other_material_ids"]
    );

    // Archived after assignment: the SKU keeps them and other edits still save.
    for (table, row) in [("sku_categories", &lists.sofas), ("materials", &lists.oak)] {
        let archive = format!("UPDATE {table} SET is_archived = true WHERE id = $1::uuid");
        app.sql(&archive, &[row]);
    }
    let edit = json!({"name": "Still editable", "colour_name": "Ink"});
    let kept = owner.patch(&path, edit).await.expect(200);
    assert_eq!(kept["category"], "Sofas");
    assert_eq!(kept["main_material"]["is_archived"], true);
    assert_eq!(kept["fabric"], "Ink Oak");
}

#[actix_web::test]
async fn test_material_rules() {
    let (_app, owner, lists) = app_with_lists().await;
    let (oak, brass) = (&lists.oak, &lists.brass);
    let twice = post(&owner, "CF-M1", json!({"other_material_ids": [oak, oak]}));
    assert_names(&twice.await, "other_material_ids");
    let both = json!({"main_material_id": oak, "other_material_ids": [oak, brass]});
    assert_names(&post(&owner, "CF-M2", both).await, "other_material_ids");
    let sku = create(&owner, "CF-M3", json!({"other_material_ids": [oak]})).await;
    let promote = json!({"main_material_id": oak});
    let promote = owner.patch(&sku_path(&sku), promote).await;
    assert_names(&promote, "main_material_id");
    let unknown = json!({"main_material_id": Uuid::new_v4()});
    let unknown = post(&owner, "CF-M4", unknown).await;
    assert_only_error(&unknown, "main_material_id", "Material not found");
}

#[actix_web::test]
async fn test_selling_and_reorder_rules() {
    let (_app, owner, _lists) = app_with_lists().await;
    let off_multiple = json!({"sell_multiple": 2, "min_sell_qty": 3});
    assert_only_error(
        &post(&owner, "CF-S1", off_multiple).await,
        "min_sell_qty",
        "Minimum quantity must be a multiple of 2",
    );
    let zero = post(&owner, "CF-S2", json!({"min_sell_qty": 0})).await;
    assert_names(&zero, "min_sell_qty");

    let sold_by_six = json!({"sell_multiple": 2, "min_sell_qty": 6});
    let sku = create(&owner, "CF-S3", sold_by_six).await;
    let path = sku_path(&sku);
    let patch = async |change: Value| owner.patch(&path, change).await;
    // Only the multiple changes: the stored minimum rises to the next valid multiple.
    let raised = patch(json!({"sell_multiple": 4})).await.expect(200);
    assert_eq!(raised["sell_multiple"], 4);
    assert_eq!(raised["min_sell_qty"], 8);
    let kept = patch(json!({"sell_multiple": 2})).await.expect(200);
    assert_eq!(kept["min_sell_qty"], 8);
    for (change, field) in [
        (json!({"min_sell_qty": 5}), "min_sell_qty"),
        (json!({"sell_multiple": null}), "sell_multiple"),
        (json!({"reorder_min": 5, "order_up_to": 4}), "order_up_to"),
    ] {
        assert_names(&patch(change).await, field);
    }
    let ok = patch(json!({"reorder_min": 5, "order_up_to": 9})).await;
    assert_eq!(ok.status(), 200);
    assert_names(&patch(json!({"reorder_min": 10})).await, "reorder_min");
    let off = patch(json!({"is_sellable": false, "do_not_reorder": true}));
    let off = off.await.expect(200);
    assert_eq!(off["is_sellable"], false);
    assert_eq!(off["do_not_reorder"], true);
}

#[actix_web::test]
async fn test_legacy_category_name_input() {
    const UNKNOWN: &str = "Unknown category 'Lamps'. Add it in Settings first.";
    let (app, owner, lists) = app_with_lists().await;
    let resolved = create(&owner, "CF-L1", json!({"category": "  sofas "})).await;
    assert_eq!(resolved["category"], "Sofas");
    assert_eq!(resolved["category_id"], lists.sofas);
    let unknown = post(&owner, "CF-L2", json!({"category": "Lamps"})).await;
    assert_only_error(&unknown, "category", UNKNOWN);
    let disagree = json!({"category": "Sofas", "category_id": lists.dining});
    assert_names(&post(&owner, "CF-L3", disagree).await, "category");
    let agree = json!({"category": "Sofas", "category_id": lists.sofas});
    let agree = create(&owner, "CF-L4", agree).await;
    assert_eq!(agree["category_id"], lists.sofas);
    assert_no_lamps(&app);
}

/// An unknown name never becomes a category.
#[track_caller]
fn assert_no_lamps(app: &TestApp) {
    let query = "SELECT id FROM sku_categories WHERE lower(name) = 'lamps'";
    assert!(app.rows(query, &[]).is_empty());
}

#[actix_web::test]
async fn test_archived_sku_new_fields_stay_locked() {
    let (app, owner, lists) = app_with_lists().await;
    let sku = create(&owner, "CF-ARCHIVED", json!({})).await;
    archive_row(&app, &sku);
    let path = sku_path(&sku);
    for change in [
        json!({"category_id": lists.sofas}),
        json!({"sell_multiple": 2}),
        json!({"other_material_ids": [lists.oak]}),
    ] {
        let refused = owner.patch(&path, change.clone()).await;
        assert_eq!(refused.status(), 409, "{change}");
    }
    let prices = format!("{path}/supplier-prices");
    let prices = owner.put(&prices, json!({"rows": []})).await;
    assert_eq!(prices.status(), 409);
}

// CSV import ----------------------------------------------------------------------------

async fn import(client: &Client, csv: &str, step: &str) -> Response {
    let file = ("inventory", "inventory.csv", "text/csv", csv.as_bytes());
    client
        .request(Method::POST, &format!("/api/v1/imports/{step}"))
        .multipart(&[], &[file])
        .send()
        .await
}

#[actix_web::test]
async fn test_csv_import_resolves_and_refuses_categories() {
    let (_app, owner, lists) = app_with_lists().await;
    let long_name = "x".repeat(65);
    let bad = format!(
        "SKU,Name,Category,Sub category,Retail Price\n\
         CSV-CF-1,Known,sofas,corner SOFAS,115.00\n\
         CSV-CF-2,Unknown,Lamps,,115.00\n\
         CSV-CF-3,Long,{long_name},,115.00\n\
         CSV-CF-4,Wrong sub,Sofas,Chairs,115.00\n"
    );
    let preview = import(&owner, &bad, "preview").await.expect(200);
    let found = preview["errors"].as_array().unwrap();
    for (line, message) in [
        (3, "Unknown category 'Lamps'. Add it in Settings first."),
        (4, "Category must be 64 characters or fewer"),
        (
            5,
            "Unknown sub-category 'Chairs'. Add it in Settings first.",
        ),
    ] {
        let reported = |error: &Value| error["row"] == line && error["message"] == message;
        assert!(found.iter().any(reported), "{line}: {message}\n{preview}");
    }
    assert!(found.iter().all(|error| error["row"] != 2), "{preview}");
    let commit = import(&owner, &bad, "commit").await.expect(400);
    // Preview and commit agree: the commit refuses with the first preview error.
    assert_eq!(commit["detail"], found[0]["message"]);

    let good =
        "SKU,Name,Category,Sub category,Retail Price\nCSV-CF-1,Known,sofas,corner SOFAS,115.00\n";
    import(&owner, good, "commit").await.expect(200);
    let found = owner.get("/api/v1/skus?q=CSV-CF-1").await.expect(200)[0].clone();
    assert_eq!(found["category"], "Sofas");
    assert_eq!(found["subcategory"], "Corner sofas");
    assert_eq!(found["category_id"], lists.sofas);
    let path = sku_path(&found);

    // Without the column a sub-category that still fits stays; a new category clears it.
    let same = "SKU,Name,Category,Retail Price\nCSV-CF-1,Known,Sofas,115.00\n";
    import(&owner, same, "commit").await.expect(200);
    let kept = owner.get(&path).await.expect(200);
    assert_eq!(kept["subcategory"], "Corner sofas");
    let moved = "SKU,Name,Category,Retail Price\nCSV-CF-1,Known,Dining room,115.00\n";
    import(&owner, moved, "commit").await.expect(200);
    let after = owner.get(&path).await.expect(200);
    assert_eq!(after["category"], "Dining room");
    assert_eq!(after.get("subcategory_id"), Some(&Value::Null));
}

// Purchase order create-SKU, intake, curated import ------------------------------------

#[actix_web::test]
async fn test_po_line_create_sku_uses_lists() {
    let (_app, owner, lists) = app_with_lists().await;
    let supplier_id = create_supplier(&owner, "CF Supplier").await;
    let line = json!({"description": "Arc sofa", "supplier_code": "ARC", "qty": 1, "factory_unit_amount": "9"});
    let order = json!({"supplier_id": supplier_id, "lines": [line]});
    let order = owner.post("/api/v1/purchase-orders", order).await;
    let order = order.expect(201);
    let path = format!(
        "/api/v1/purchase-orders/{}/lines/{}/sku",
        id(&order),
        id(&order["lines"][0])
    );
    let base = json!({"our_ref": "CF-PO", "our_barcode": "CF-PO", "name": "Arc", "design": "Arc"});
    let mut unknown = base.clone();
    unknown["category"] = json!("Lamps");
    assert_only_error(
        &owner.post(&path, unknown).await,
        "category",
        "Unknown category 'Lamps'. Add it in Settings first.",
    );
    let mut known = base;
    known["category_id"] = json!(lists.sofas);
    known["colour_name"] = json!("Oat");
    known["main_material_id"] = json!(lists.boucle);
    let created = owner.post(&path, known).await.expect(200);
    let line = &created["lines"][0];
    assert_eq!(line["fabric"], "Oat Bouclé");
    let sku = format!("{SKUS}/{}", line["sku_id"].as_str().unwrap());
    let sku = owner.get(&sku).await.expect(200);
    assert_eq!(sku["category"], "Sofas");
    assert_eq!(sku["colour_name"], "Oat");
}

/// Python asks the service which SKUs of an archive qualify. Here an owner previews the
/// archive, which needs a SKU that is already in the curated catalogue.
#[actix_web::test]
async fn test_curated_import_reads_shop_section_from_category() {
    let (app, owner, lists) = app_with_lists().await;
    // A name that SHOP_CATEGORIES does not know, but a row with a shop section, qualifies...
    let lounge = json!({"name": "Lounge", "shop_category": "sofas-armchairs"});
    let lounge = insert(&app, "sku_categories", lounge);
    let on_shop = create(&owner, "CF-SHOP-1", json!({"category_id": lounge})).await;
    // ...and a name it does know, on a row without one, does not.
    app.sql(
        "UPDATE sku_categories SET shop_category = NULL WHERE id = $1::uuid",
        &[&lists.sofas],
    );
    let off_shop = create(&owner, "CF-SHOP-2", json!({"category_id": lists.sofas})).await;
    app.sql("UPDATE skus SET storefront_catalogue_selected = true", &[]);

    let preview = async |sku: &Value| {
        let photos = [11, 22, 33].map(|shade| jpeg(65, 65, shade));
        let our_ref = sku["our_ref"].as_str().unwrap();
        let archive = catalogue(&[(id(sku), our_ref, &photos)]).build();
        upload_archive(&owner, &archive, false, Some("sku")).await
    };
    let accepted = preview(&on_shop).await.expect(200);
    assert_eq!(accepted["selected_skus"], 1);
    let refused = preview(&off_shop).await;
    assert_eq!(refused.status(), 400, "{}", refused.text());
    assert!(refused.detail().contains("no storefront category"));
}

// Search ---------------------------------------------------------------------------------

#[actix_web::test]
async fn test_search_hits_carry_selling_fields_and_escape_wildcards() {
    let (_app, owner, lists) = app_with_lists().await;
    let rules = json!({"category_id": lists.sofas, "sell_multiple": 2, "min_sell_qty": 4});
    let sku = create(&owner, "SRCH_100%", rules).await;
    let price = json!({"retail_inc_vat": "115.00"});
    owner.patch(&sku_path(&sku), price).await.expect(200);
    create(&owner, "SRCHX1000", json!({})).await;
    let search = async |text: &str| {
        let request = owner.request(Method::GET, "/api/v1/search");
        let found = request.query(&[("q", text)]).send().await.expect(200);
        assert_eq!(found["skus"].as_array().unwrap().len(), 1, "{found}");
        row(&found["skus"], "our_ref", "SRCH_100%").clone()
    };
    let hit = search("SRCH_100%").await;
    assert_eq!(hit["category"], "Sofas");
    assert_eq!(hit["has_photo"], false);
    assert_eq!(hit["is_kit"], false);
    assert_eq!(hit["available"], 0.0);
    assert_eq!(hit["retail_inc_vat"], "115.00");
    assert_eq!(hit["sell_multiple"], 2);
    assert_eq!(hit["min_sell_qty"], 4);
    // "_" is literal too: it must not match the X in SRCHX1000.
    search("SRCH_1").await;
}

// Finish label survives resends; startup category re-link; accent folding -----------------

#[actix_web::test]
async fn test_resending_unchanged_colour_or_material_keeps_legacy_label() {
    let (_app, owner, lists) = app_with_lists().await;
    // A backfilled SKU whose label came from the old free-text fabric.
    let legacy = json!({"design": "Arc", "fabric": "Oat Bouclé Special"});
    let sku = create(&owner, "CF-KEEP", legacy).await;
    // Already "-" for this design.
    create(&owner, "CF-KEEP-DASH", json!({"design": "Arc"})).await;
    let path = sku_path(&sku);
    for (change, label) in [
        (
            json!({"colour_name": null, "retail_inc_vat": "100.00"}),
            "Oat Bouclé Special",
        ),
        (json!({"main_material_id": null}), "Oat Bouclé Special"),
        (
            json!({"colour_name": "", "main_material_id": null}),
            "Oat Bouclé Special",
        ),
        (json!({"colour_name": "Oat"}), "Oat"),
        // An unchanged value, and the derived label wins.
        (json!({"colour_name": "Oat", "fabric": "Ignored"}), "Oat"),
        (json!({"main_material_id": lists.boucle}), "Oat Bouclé"),
        (
            json!({"colour_name": "Oat", "main_material_id": lists.boucle}),
            "Oat Bouclé",
        ),
    ] {
        assert_label(&owner, &path, change, label).await;
    }

    // The legacy rule still applies when fabric is sent to a SKU with neither set.
    let legacy = create(&owner, "CF-KEEP-LEGACY", json!({"fabric": "Old"})).await;
    let retyped = json!({"colour_name": null, "fabric": "Retyped"});
    assert_label(&owner, &sku_path(&legacy), retyped, "Retyped").await;
}

/// The startup step that repairs category links, for the home business.
fn relink(app: &TestApp) {
    startup::run(app.state()).unwrap_or_else(|cause| panic!("startup failed: {cause}"));
}

/// Python calls the repair itself. Here the startup that contains it runs again.
#[actix_web::test]
async fn test_startup_relink_repairs_old_backend_category_writes() {
    let (app, _owner, lists) = app_with_lists().await;
    // What the previous backend writes: the text only.
    let old_style = |our_ref: &str, category: Value, extra: Value| {
        let mut row = json!({
            "our_ref": our_ref,
            "our_barcode": our_ref,
            "name": our_ref,
            "design": our_ref,
            "fabric": "-",
            "category": category,
        });
        for (column, value) in extra.as_object().unwrap() {
            row[column] = value.clone();
        }
        insert(&app, "skus", row);
    };
    let sofas = json!({"category_id": lists.sofas});
    let corner = json!({"category_id": lists.sofas, "subcategory_id": lists.corner});
    old_style("RL-1", json!(" sofas "), json!({}));
    old_style("RL-2", json!("Dining room"), corner.clone());
    old_style("RL-3", json!("Lamps"), json!({}));
    old_style("RL-4", Value::Null, sofas);
    old_style("RL-5", json!("Sofas"), corner.clone());
    // The old backend renamed the text to an unmanaged name but left the link.
    old_style("RL-6", json!("Lamps"), corner);
    let decor = ensure_category(&app, "Décor");
    // The same name once accents are folded.
    old_style("RL-7", json!(" decor "), json!({"category_id": decor}));
    let other = app.add_team("relink-other-org");
    // Startup repairs each active business by itself; this one must not be touched.
    app.sql(
        "UPDATE teams SET status = 'suspended' WHERE id = $1::uuid",
        &[&other.to_string()],
    );
    let foreign_sofas = json!({"team_id": other, "name": "Sofas"});
    let foreign_sofas = insert(&app, "sku_categories", foreign_sofas);
    old_style("RL-FOREIGN", json!("Sofas"), json!({"team_id": other}));
    let foreign_stale = json!({"team_id": other, "category_id": foreign_sofas});
    old_style("RL-FOREIGN-2", json!("Lamps"), foreign_stale);

    let rows = || {
        app.rows(
            "SELECT our_ref, category, category_id, subcategory_id, updated_at FROM skus
             WHERE our_ref LIKE 'RL-%' ORDER BY our_ref",
            &[],
        )
    };
    let before = rows();
    relink(&app);
    let after = rows();
    // Python's `(4, 2)`: four are fixed. The two it only reports, RL-3 and RL-6, are logged.
    let fixed: Vec<&str> = before
        .iter()
        .zip(&after)
        .filter(|(old, new)| old != new)
        .map(|(_, new)| new["our_ref"].as_str().unwrap())
        .collect();
    assert_eq!(fixed, ["RL-1", "RL-2", "RL-4", "RL-6"]);
    for (our_ref, category, category_id, subcategory_id) in [
        ("RL-1", Some("Sofas"), Some(&lists.sofas), None),
        ("RL-2", Some("Dining room"), Some(&lists.dining), None),
        ("RL-3", Some("Lamps"), None, None),
        ("RL-4", None, None, None),
        (
            "RL-5",
            Some("Sofas"),
            Some(&lists.sofas),
            Some(&lists.corner),
        ),
        ("RL-6", Some("Lamps"), None, None),
        ("RL-7", Some(" decor "), Some(&decor), None),
        ("RL-FOREIGN", Some("Sofas"), None, None),
        ("RL-FOREIGN-2", Some("Lamps"), Some(&foreign_sofas), None),
    ] {
        let found = after.iter().find(|row| row["our_ref"] == our_ref).unwrap();
        assert_eq!(
            pick(found, &["category", "category_id", "subcategory_id"]),
            json!({
                "category": category,
                "category_id": category_id,
                "subcategory_id": subcategory_id,
            }),
            "{our_ref}"
        );
    }
    // Idempotent: only the unmanaged names are reported again.
    relink(&app);
    assert_eq!(rows(), after);
    assert_no_lamps(&app);
}
