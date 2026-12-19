//! Lists send what the screen shows: pickers get columns, never whole records.
//!
//! Each light list must agree with the full list beside it, keep its permissions and cost
//! masking, and stay at a fixed number of statements.

use std::collections::{BTreeMap, BTreeSet};

use actix_web::http::Method;
use chrono::Utc;
use rust_decimal::Decimal;
use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::support::{
    Client, TestApp,
    factories::rows::{business_with_owner, insert, insert_all, owner_id, pick},
    row,
};

const LIGHT_LISTS: [&str; 8] = [
    "/api/v1/accounts/options",
    "/api/v1/skus/options",
    "/api/v1/skus/labels",
    "/api/v1/price-lists/options",
    "/api/v1/inventory/levels",
    "/api/v1/customers/options",
    "/api/v1/suppliers/options",
    "/api/v1/proformas/options",
];

struct Sku {
    id: String,
    our_ref: String,
}

fn sku_row(our_ref: &str) -> Value {
    json!({"our_ref": our_ref, "our_barcode": our_ref, "name": our_ref, "design": our_ref, "fabric": our_ref})
}

fn set(app: &TestApp, sku: &Sku, change: &str) {
    app.sql(
        &format!("UPDATE skus SET {change} WHERE id = $1::uuid"),
        &[&sku.id],
    );
}

fn proforma(supplier_id: &str, number: &str, date: &str, archived: bool) -> Value {
    json!({
        "supplier_id": supplier_id,
        "invoice_number": number,
        "invoice_date": date,
        "currency": "USD",
        "pdf_storage_key": "synthetic.pdf",
        "is_archived": archived,
    })
}

fn today() -> String {
    Utc::now().date_naive().to_string()
}

/// The home business's locations by name.
fn locations(app: &TestApp) -> Vec<String> {
    let rows = app.rows(
        "SELECT id FROM locations WHERE team_id = $1::uuid ORDER BY name",
        &[&app.team_id().to_string()],
    );
    rows.iter()
        .map(|row| row["id"].as_str().unwrap().to_owned())
        .collect()
}

/// `count` SKUs, each priced on one list, in stock at both locations, plus a customer each.
fn seed(app: &TestApp, count: usize, prefix: &str) -> Vec<Sku> {
    let refs: Vec<_> = (0..count)
        .map(|index| format!("{prefix}-{index:03}"))
        .collect();
    let rows = refs.iter().enumerate().map(|(index, our_ref)| {
        let mut row = sku_row(our_ref);
        let extra = json!({
            "category": (index % 2 == 1).then_some("Sofas"),
            "supplier_ref": format!("S-{index}"),
            "retail_ex_vat": Decimal::new(1_001_234, 4) + Decimal::from(index),
            "wholesale_ex_vat": "80.00",
            "photo_storage_key": index.is_multiple_of(3).then_some("skus/a.jpg"),
            "sell_multiple": 2,
            "min_sell_qty": 4,
        });
        row.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        row
    });
    let ids = insert_all(app, "skus", rows.collect());
    let price_list = insert(
        app,
        "price_lists",
        json!({"name": format!("{prefix} list")}),
    );
    let supplier = insert(
        app,
        "suppliers",
        json!({"name": format!("{prefix} supplier")}),
    );
    insert(
        app,
        "proformas",
        proforma(&supplier, &format!("{prefix}-PRO"), &today(), false),
    );
    let of_each = |make: &dyn Fn(&String) -> Value| ids.iter().map(make).collect::<Vec<_>>();
    insert_all(
        app,
        "price_list_items",
        of_each(&|id| json!({"price_list_id": price_list, "sku_id": id, "unit_ex_vat": 50})),
    );
    for (step, location) in locations(app).iter().enumerate() {
        insert_all(
            app,
            "location_stock",
            of_each(&|id| {
                json!({"sku_id": id, "location_id": location, "on_hand": 1.5 + step as f64,
                       "unit_cost_zar": 60 + step})
            }),
        );
    }
    let customers = refs
        .iter()
        .map(|our_ref| json!({"name": format!("{prefix} customer {our_ref}")}));
    insert_all(app, "customers", customers.collect());
    ids.into_iter()
        .zip(refs)
        .map(|(id, our_ref)| Sku { id, our_ref })
        .collect()
}

async fn get(client: &Client, path: &str) -> Value {
    client.get(path).await.expect(200)
}

fn list(value: &Value) -> &Vec<Value> {
    value.as_array().unwrap()
}

fn values<'a>(rows: &'a Value, field: &str) -> Vec<&'a str> {
    list(rows)
        .iter()
        .map(|row| row[field].as_str().unwrap())
        .collect()
}

/// Every row of the full list cut down to these keys.
fn cut(full: &Value, keys: &[&str]) -> Value {
    list(full).iter().map(|row| pick(row, keys)).collect()
}

#[actix_web::test]
async fn test_light_lists_need_a_sign_in_and_nothing_more() {
    let app = TestApp::new().await;
    let warehouse = app.sign_in("warehouse@example.com").await;
    for path in LIGHT_LISTS {
        assert_eq!(app.anonymous().get(path).await.status(), 401, "{path}");
        assert_eq!(warehouse.get(path).await.status(), 200, "{path}");
    }
}

#[actix_web::test]
async fn test_sku_options_agree_with_the_full_list() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let skus = seed(&app, 4, "LIGHT");
    set(&app, &skus[0], "is_sellable = false");
    set(
        &app,
        &skus[1],
        "gallery_photo_keys = ARRAY['skus/1.jpg', 'skus/2.jpg', 'skus/3.jpg']",
    );
    set(
        &app,
        &skus[2],
        "till_no_stock_required = true, exclude_from_commission = true",
    );
    set(&app, &skus[3], "is_archived = true");
    insert(
        &app,
        "sku_bom_lines",
        json!({"parent_sku_id": skus[0].id, "component_sku_id": skus[2].id, "qty": 1}),
    );

    for lifecycle in ["active", "all"] {
        let full = get(&owner, &format!("/api/v1/skus?lifecycle={lifecycle}")).await;
        let options = get(
            &owner,
            &format!("/api/v1/skus/options?lifecycle={lifecycle}"),
        )
        .await;
        assert_eq!(values(&options, "id"), values(&full, "id"));
        assert_eq!(
            values(&options, "id").contains(&skus[3].id.as_str()),
            lifecycle == "all"
        );
        for (option, row) in list(&options).iter().zip(list(&full)) {
            assert_eq!(option.get("photo_version"), row.get("photo_version"));
            assert!(option.get("photo_version").is_some());
            assert_eq!(option["has_photo"], !row["photo_storage_key"].is_null());
            for (key, value) in option.as_object().unwrap() {
                if key != "has_photo" {
                    assert_eq!(Some(value), row.get(key), "{key}");
                }
                assert!(!key.contains("cost"), "{key}");
            }
        }
        assert_eq!(row(&options, "id", &skus[0].id)["is_kit"], true);
        assert_eq!(row(&options, "id", &skus[2].id)["is_kit"], false);
    }
    let unknown = owner.get("/api/v1/skus/options?lifecycle=gone").await;
    assert_eq!(unknown.status(), 422);
}

#[actix_web::test]
async fn test_sku_labels_search_across_active_catalogue_before_limiting() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let skus = seed(&app, 32, "LIGHT");
    set(&app, &skus[31], "name = 'Oak 10%_wide'");
    set(&app, &skus[30], "name = 'Oak 100 wide'");
    set(&app, &skus[29], "is_archived = true");
    let path = "/api/v1/skus/labels";
    let sale = get(&owner, "/api/v1/skus/options").await;
    let labels = cut(&sale, &["id", "our_ref", "name"]);
    let last = json!([list(&labels).last().unwrap()]);
    assert_eq!(get(&owner, path).await, labels);
    assert_eq!(
        get(&owner, &format!("{path}?limit=25")).await,
        json!(list(&labels)[..25])
    );
    assert_eq!(
        get(&owner, &format!("{path}?q=light-031&limit=1")).await,
        last
    );
    assert_eq!(get(&owner, &format!("{path}?q=10%25_")).await, last);
    assert_eq!(get(&owner, &format!("{path}?q=light-029")).await, json!([]));
    assert_eq!(owner.get(&format!("{path}?limit=0")).await.status(), 422);
}

#[actix_web::test]
async fn test_barcode_and_location_filters() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let skus = seed(&app, 2, "LIGHT");
    let (stocked, archived) = (&skus[0], &skus[1]);
    set(&app, archived, "is_archived = true");
    // The barcode of these SKUs is their reference.
    let by_barcode = async |barcode: &str, rest: &str| {
        let path = format!("/api/v1/skus/options?our_barcode={barcode}{rest}");
        get(&owner, &path).await
    };
    assert_eq!(
        values(&by_barcode(&stocked.our_ref, "").await, "id"),
        [&stocked.id]
    );
    let lower = stocked.our_ref.to_lowercase();
    assert_eq!(by_barcode(&lower, "").await, json!([]));
    assert_eq!(by_barcode(&archived.our_ref, "").await, json!([]));
    let any = by_barcode(&archived.our_ref, "&lifecycle=all").await;
    assert_eq!(values(&any, "id"), [&archived.id]);
    let path = "/api/v1/inventory/levels?sku_id=";
    let levels = get(&owner, &format!("{path}{}", stocked.id)).await;
    assert_eq!(values(&levels, "sku_id"), [&stocked.id]);
    let unknown = get(&owner, &format!("{path}{}", Uuid::new_v4())).await;
    assert_eq!(unknown, json!([]));
}

#[actix_web::test]
async fn test_supplier_and_proforma_picker_columns() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = |name: &str, archived: bool| {
        let currency = if archived { "USD" } else { "ZAR" };
        let row = json!({"name": name, "default_currency": currency, "is_archived": archived});
        insert(&app, "suppliers", row)
    };
    let active = supplier("Options funded", false);
    let gone = supplier("Options gone", true);
    for (supplier, number, archived, date) in [
        (&active, "LATER", false, "2026-01-02"),
        (&active, "EARLIER", false, "2026-01-01"),
        (&active, "OLD", true, "2026-01-03"),
        (&gone, "DIFFERENT-SUPPLIER", false, "2026-01-04"),
    ] {
        insert(
            &app,
            "proformas",
            proforma(supplier, number, date, archived),
        );
    }
    let path = "/api/v1/suppliers";
    for flag in ["false", "true"] {
        let full = get(&owner, &format!("{path}?archived={flag}")).await;
        assert_eq!(
            get(&owner, &format!("{path}/options?archived={flag}")).await,
            cut(&full, &["id", "name", "default_currency", "is_archived"])
        );
    }
    let all = get(&owner, &format!("{path}/options?archived=all")).await;
    let ours: Vec<_> = list(&all)
        .iter()
        .filter(|row| row["name"].as_str().unwrap().starts_with("Options "))
        .map(|row| row["id"].as_str().unwrap())
        .collect();
    assert_eq!(ours, [&active, &gone]);
    let other = owner.get(&format!("{path}/options?archived=other")).await;
    assert_eq!(other.status(), 422);
    let full = get(&owner, "/api/v1/proformas").await;
    assert_eq!(
        get(&owner, "/api/v1/proformas/options").await,
        cut(
            &full,
            &[
                "id",
                "supplier_id",
                "invoice_number",
                "invoice_date",
                "is_archived"
            ]
        )
    );
    let path = format!("/api/v1/proformas/options?supplier_id={active}");
    let options = get(&owner, &path).await;
    assert_eq!(values(&options, "invoice_number"), ["LATER", "EARLIER"]);
}

#[actix_web::test]
async fn test_price_list_options_are_the_active_lists_by_name() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    for row in [
        json!({"name": "Light B", "till_require_listed_price": true}),
        json!({"name": "Light A"}),
        json!({"name": "Light C", "is_archived": true}),
    ] {
        insert(&app, "price_lists", row);
    }
    let full = get(&owner, "/api/v1/price-lists").await;
    assert_eq!(
        get(&owner, "/api/v1/price-lists/options").await,
        cut(
            &full,
            &[
                "id",
                "name",
                "till_require_listed_price",
                "is_cin7_generated"
            ]
        )
    );
    let mut names = values(&full, "name");
    names.retain(|name| name.starts_with("Light"));
    assert_eq!(names, ["Light A", "Light B"]);
}

#[actix_web::test]
async fn test_inventory_levels_agree_with_the_full_list() {
    let app = TestApp::new().await;
    let skus = seed(&app, 2, "LIGHT");
    let empty = insert(&app, "skus", sku_row("LIGHT-EMPTY"));
    insert(&app, "skus", sku_row("LIGHT-ORDERED"));
    insert(
        &app,
        "location_stock",
        json!({"sku_id": empty, "location_id": locations(&app)[0], "on_hand": 0}),
    );
    for (email, sees_cost) in [("owner@example.com", true), ("till@example.com", false)] {
        let client = app.sign_in(email).await;
        let full = get(&client, "/api/v1/inventory").await;
        let levels = get(&client, "/api/v1/inventory/levels").await;

        let on_hand = list(&full)
            .iter()
            .filter(|row| row["on_hand"].as_f64().unwrap() > 0.0)
            .map(|row| row["sku_id"].as_str().unwrap());
        let shown: BTreeSet<_> = values(&levels, "sku_id").into_iter().collect();
        assert_eq!(shown, on_hand.collect());
        assert!(!shown.contains(empty.as_str()) && shown.contains(skus[0].id.as_str()));
        for level in list(&levels) {
            let sku_id = level["sku_id"].as_str().unwrap();
            let row = row(&full, "sku_id", sku_id);
            let places: Vec<Value> = list(&row["locations"])
                .iter()
                .map(|place| {
                    let kept = place
                        .as_object()
                        .unwrap()
                        .iter()
                        .filter(|(key, _)| *key != "bins");
                    let kept: Map<_, _> = kept.map(|(k, v)| (k.clone(), v.clone())).collect();
                    Value::Object(kept)
                })
                .collect();
            let expected = json!({
                "sku_id": sku_id,
                "on_hand": row["on_hand"],
                "unit_cost_zar": row["unit_cost_zar"],
                "locations": places,
            });
            assert_eq!(*level, expected);
            let costs = list(&level["locations"])
                .iter()
                .map(|place| &place["unit_cost_zar"]);
            for cost in costs.chain([&level["unit_cost_zar"]]) {
                assert_eq!(!cost.is_null(), sees_cost, "{email}");
            }
        }
    }
}

#[actix_web::test]
async fn test_customer_options_agree_with_the_full_list() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    for row in [
        json!({"name": "Light open", "email": "open@example.com", "phone": "0820000001"}),
        json!({"name": "Light held", "on_hold": true, "payment_terms_days": 30,
               "customer_type": "trade", "price_classification": "Stockist"}),
        json!({"name": "Light gone", "is_archived": true}),
    ] {
        insert(&app, "customers", row);
    }
    let active = get(&owner, "/api/v1/customers?archived=false").await;
    let archived = get(&owner, "/api/v1/customers?archived=true").await;
    let keys = [
        "id",
        "name",
        "email",
        "phone",
        "is_archived",
        "customer_type",
        "price_classification",
        "price_list_id",
        "payment_terms_days",
        "on_hold",
    ];
    let path = "/api/v1/customers/options";
    // Equality also proves the options hold these keys and no others.
    assert_eq!(get(&owner, path).await, cut(&active, &keys));
    assert!(!list(&active).is_empty());
    assert_eq!(
        get(&owner, &format!("{path}?archived=true")).await,
        cut(&archived, &keys)
    );
    let everyone = get(&owner, &format!("{path}?archived=all")).await;
    let ids = |rows: &Value| -> BTreeSet<String> {
        values(rows, "id").into_iter().map(str::to_owned).collect()
    };
    assert_eq!(ids(&everyone), &ids(&active) | &ids(&archived));
    let mut names = values(&everyone, "name");
    names.retain(|name| name.starts_with("Light"));
    assert_eq!(names, ["Light gone", "Light held", "Light open"]);
}

/// Python also counts ORM objects per row and expects none. Diesel builds none; what is
/// left to guard is that no list asks one question per row.
#[actix_web::test]
async fn test_light_lists_do_not_cost_more_per_row() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let grow = |prefix: &str| {
        let skus = seed(&app, 3, prefix);
        let common = json!({"location_id": locations(&app)[0], "status": "completed", "created_by_user_id": owner_id(&app)});
        let with = |extra: Value| {
            let mut row = common.clone();
            row.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            row
        };
        let count = insert(&app, "stocktakes", with(json!({"started_at": "now"})));
        let adjustment = insert(&app, "stock_adjustments", with(json!({"reason": "damage"})));
        for sku in &skus {
            insert(
                &app,
                "stocktake_lines",
                json!({"stocktake_id": count, "sku_id": sku.id, "expected_qty": 1}),
            );
            insert(
                &app,
                "stock_adjustment_lines",
                json!({"adjustment_id": adjustment, "sku_id": sku.id, "qty_delta": 1}),
            );
        }
    };
    let paths = LIGHT_LISTS.iter().chain(&[
        "/api/v1/price-lists",
        "/api/v1/reports/sku-lead-times",
        "/api/v1/stocktakes?include_lines=false",
        "/api/v1/adjustments?include_lines=false",
    ]);
    let cost = async || {
        let mut statements = BTreeMap::new();
        for path in paths.clone() {
            app.take_statements();
            let rows = get(&owner, path).await;
            // The lead time report is an object, the others are lists.
            let empty = rows.as_array().is_some_and(Vec::is_empty);
            assert!(!empty && !rows.is_null(), "{path}");
            statements.insert(*path, app.take_statements().len());
        }
        statements
    };
    grow("FIRST");
    let few = cost().await;
    grow("SECOND");
    assert_eq!(cost().await, few);
    assert!(few.values().all(|statements| *statements > 0));
}

#[actix_web::test]
async fn test_latest_in_progress_stocktake_filters_before_limit() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let path = "/api/v1/stocktakes";
    let latest = format!("{path}?include_lines=false&status=in_progress&limit=1");
    assert_eq!(get(&owner, &latest).await, json!([]));
    let locations = locations(&app);
    for (started_at, location, status) in [
        ("2026-01-01", &locations[0], "in_progress"),
        ("2026-01-02", &locations[1], "in_progress"),
        ("2026-01-03", &locations[0], "cancelled"),
        ("2026-01-04", &locations[1], "completed"),
    ] {
        insert(
            &app,
            "stocktakes",
            json!({"location_id": location, "status": status, "started_at": started_at,
                   "created_by_user_id": owner_id(&app)}),
        );
    }
    let history = get(&owner, &format!("{path}?include_lines=false")).await;
    assert_eq!(
        values(&history, "status"),
        ["completed", "cancelled", "in_progress", "in_progress"]
    );
    assert_eq!(get(&owner, &latest).await, json!([history[2]]));
    for refused in ["status=invalid", "limit=0"] {
        let answer = owner.get(&format!("{path}?{refused}")).await;
        assert_eq!(answer.status(), 422, "{refused}");
    }
}

#[actix_web::test]
async fn test_document_lists_can_leave_their_lines_out() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let skus = seed(&app, 1, "LIGHT");
    let (location, user) = (&locations(&app)[0], owner_id(&app));
    let count = insert(
        &app,
        "stocktakes",
        json!({"location_id": location, "created_by_user_id": user, "status": "completed", "started_at": "now"}),
    );
    let adjustment = insert(
        &app,
        "stock_adjustments",
        json!({"location_id": location, "created_by_user_id": user, "status": "completed", "reason": "damage"}),
    );
    insert(
        &app,
        "stocktake_lines",
        json!({"stocktake_id": count, "sku_id": skus[0].id, "expected_qty": 1}),
    );
    insert(
        &app,
        "stock_adjustment_lines",
        json!({"adjustment_id": adjustment, "sku_id": skus[0].id, "qty_delta": 1}),
    );
    for path in ["/api/v1/stocktakes", "/api/v1/adjustments"] {
        let mut full = get(&owner, path).await;
        assert_eq!(list(&full[0]["lines"]).len(), 1, "{path}");
        for row in full.as_array_mut().unwrap() {
            row["lines"] = json!([]);
        }
        assert_eq!(
            get(&owner, &format!("{path}?include_lines=false")).await,
            full
        );
    }
}

fn invoice(app: &TestApp, customer_id: &str, number: &str) -> String {
    let today = today();
    insert(
        app,
        "tax_invoices",
        json!({"invoice_number": number, "customer_id": customer_id, "issue_date": today, "due_date": today,
               "subtotal_ex_vat": 100, "vat_amount": 15, "vat_rate": "0.15", "total_inc_vat": 115}),
    )
}

#[actix_web::test]
async fn test_open_picks_leave_out_cancelled_and_invoiced() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = insert(&app, "customers", json!({"name": "Light pick buyer"}));
    let invoice_id = invoice(&app, &customer, "LIGHT-INV");
    for (name, status, invoice_id) in [
        ("open", "staged", None),
        ("cancelled", "cancelled", None),
        ("sold", "picking", Some(&invoice_id)),
    ] {
        insert(
            &app,
            "picks",
            json!({"number": format!("LIGHT-{name}"), "source_type": "till", "status": status, "invoice_id": invoice_id}),
        );
    }
    let numbers = async |query: &str| -> BTreeSet<String> {
        let rows = get(&owner, &format!("/api/v1/picks?source_type=till{query}")).await;
        let numbers = values(&rows, "number").into_iter().map(str::to_owned);
        numbers
            .filter(|number| number.starts_with("LIGHT"))
            .collect()
    };
    let expected = |names: &[&str]| -> BTreeSet<String> {
        names.iter().map(|name| format!("LIGHT-{name}")).collect()
    };
    assert_eq!(numbers("").await, expected(&["open", "cancelled", "sold"]));
    assert_eq!(numbers("&open_only=true").await, expected(&["open"]));
    assert_eq!(
        numbers("&exclude_status=cancelled&exclude_status=staged").await,
        expected(&["sold"])
    );
}

#[actix_web::test]
async fn test_account_options_include_archived_and_omit_balances() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let account = insert(
        &app,
        "accounts",
        json!({"code": "PICK", "name": "Historical account", "type": "asset", "is_archived": true}),
    );
    let full = get(&owner, "/api/v1/accounts").await;
    let options = get(&owner, "/api/v1/accounts/options").await;
    assert_eq!(
        options,
        cut(
            &full,
            &[
                "id",
                "code",
                "name",
                "type",
                "is_bank",
                "tax_treatment",
                "is_archived"
            ]
        )
    );
    assert_eq!(row(&options, "id", &account)["is_archived"], true);
}

#[actix_web::test]
async fn test_credit_notes_by_invoice_preserve_total_and_order() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = insert(&app, "customers", json!({"name": "Options credited"}));
    let invoices: Vec<_> = (0..3)
        .map(|n| invoice(&app, &customer, &format!("OPT-INV-{n}")))
        .collect();
    for (n, invoice_id) in invoices.iter().enumerate() {
        insert(
            &app,
            "credit_notes",
            json!({"credit_note_number": format!("OPT-CN-{n}"), "invoice_id": invoice_id, "issue_date": today(),
                   "subtotal_ex_vat": 100, "total_inc_vat": 115, "vat_rate": "0.15", "vat_amount": 15}),
        );
    }
    let search = async |ids: &[&str], rest: &[(&str, &str)]| {
        let ids = ids.iter().map(|id| ("invoice_id", *id));
        let query: Vec<_> = ids.chain(rest.iter().copied()).collect();
        let request = owner.request(Method::GET, "/api/v1/credit-notes");
        request.query(&query).send().await
    };
    let ids = [invoices[0].as_str(), invoices[2].as_str()];
    let page = search(&ids, &[("limit", "1")]).await.expect(200);
    assert_eq!(page["total"], 2);
    assert_eq!(values(&page["items"], "invoice_id"), [ids[1]]);
    let found = search(&ids, &[("q", "OPT-CN-0")]).await.expect(200);
    assert_eq!(found["total"], 1);
    assert_eq!(search(&[ids[0]; 101], &[]).await.status(), 422);
}

#[actix_web::test]
async fn test_delivery_line_filters_preserve_counts_and_page_order() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = insert(&app, "customers", json!({"name": "Delivery picker"}));
    let sku_id = insert(&app, "skus", sku_row("OPTIONS-DELIVERY"));
    let documents: [(&str, &[&str]); 2] = [
        ("DL-1", &["Sofa 10%_off", "SOFA"]),
        ("DL-2", &["Sofa 100 off"]),
    ];
    for (number, descriptions) in documents {
        let invoice_id = invoice(&app, &customer, number);
        let delivery = insert(
            &app,
            "deliveries",
            json!({"delivery_number": number, "source_type": "invoice", "invoice_id": invoice_id,
                   "location_id": locations(&app)[0], "status": "draft", "created_by_user_id": owner_id(&app)}),
        );
        for description in descriptions {
            insert(
                &app,
                "delivery_lines",
                json!({"delivery_id": delivery, "sku_id": sku_id, "description": description, "qty": 3, "sort_order": 0}),
            );
        }
    }
    let page = async |filters: &[(&str, &str)]| {
        let request = owner.request(Method::GET, "/api/v1/deliveries?status=draft");
        request.query(filters).send().await.expect(200)
    };

    let all = page(&[]).await;
    let selected = page(&[
        ("line_sku_id", &sku_id),
        ("line_description", "sOfA"),
        ("limit", "1"),
    ])
    .await;
    assert_eq!(selected["total"], 2);
    let first = list(&all["items"])
        .iter()
        .find(|row| row["delivery_number"] == "DL-1" || row["delivery_number"] == "DL-2");
    assert_eq!(selected["items"], json!([first.unwrap()]));
    let exact = page(&[("line_description", "%_")]).await;
    assert_eq!(values(&exact["items"], "delivery_number"), ["DL-1"]);
    assert_eq!(exact["items"][0]["line_count"], 2);
    let unknown = Uuid::new_v4().to_string();
    assert_eq!(page(&[("line_sku_id", &unknown)]).await["total"], 0);
}

/// Each business sees its own rows only.
#[actix_web::test]
async fn test_light_lists_stay_inside_the_organisation() {
    let app = TestApp::new().await;
    let mut businesses = Vec::new();
    for slug in ["proof-a", "proof-b"] {
        let (team, owner) = business_with_owner(&app, slug);
        let name = format!("Light {slug}");
        let add = |table: &str, mut row: Value| {
            row["team_id"] = json!(team);
            insert(&app, table, row)
        };
        let sku = add("skus", sku_row(&format!("LIGHT-{slug}")));
        let customer = add("customers", json!({"name": name}));
        let price_list = add("price_lists", json!({"name": name}));
        let place = add("locations", json!({"name": name, "type": "showroom"}));
        let account = add(
            "accounts",
            json!({"code": "PICK", "name": name, "type": "asset"}),
        );
        let supplier = add("suppliers", json!({"name": name}));
        let document = add(
            "proformas",
            proforma(&supplier, "LIGHT-PRO", &today(), false),
        );
        add(
            "location_stock",
            json!({"sku_id": sku, "location_id": place, "on_hand": 1}),
        );
        let own = [
            ("/api/v1/skus/options?lifecycle=all", sku.clone()),
            ("/api/v1/skus/labels", sku.clone()),
            ("/api/v1/price-lists/options", price_list),
            ("/api/v1/inventory/levels", sku),
            ("/api/v1/customers/options?archived=all", customer),
            ("/api/v1/suppliers/options?archived=all", supplier),
            ("/api/v1/proformas/options", document),
            ("/api/v1/accounts/options", account),
        ];
        businesses.push((owner, own));
    }
    for (mine, theirs) in [(0, 1), (1, 0)] {
        let (client, own) = &businesses[mine];
        for (index, (path, own_id)) in own.iter().enumerate() {
            let rows = get(client, path).await;
            let id = |row: &Value| row.get("id").unwrap_or(&row["sku_id"]).clone();
            let ids: Vec<Value> = list(&rows).iter().map(id).collect();
            assert!(ids.contains(&json!(own_id)), "{path}");
            let foreign = &businesses[theirs].1[index].1;
            assert!(!ids.contains(&json!(foreign)), "{path}");
        }
    }
}
