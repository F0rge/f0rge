//! The record workspace filters a light index and loads whole records for the page alone.
//!
//! The reference here does it the slow way: it takes every record from the resource's own
//! list endpoint, then filters, sorts and slices those (`workspace_rules`). Both must agree on
//! ids, order, totals, counts, revisions, selections and items, for every filterable field,
//! operator and sort.

// `<test>__<case>` is how the ledger finds the cases of a parametrised Python test.
#![allow(non_snake_case)]

use std::collections::HashMap;

use rust_decimal::Decimal;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, TestApp,
    factories::{
        record_workspace::query,
        rows::{insert, insert_all, owner_id, pick},
        skus::id,
        values::text,
        workspace_data::{merged, seed_workspace},
        workspace_registry::{Definition, Kind, definition},
        workspace_rules::{answer, claims, revision, value_of},
    },
};

const WORKSPACES: &str = "/api/v1/record-workspaces";

/// Every page of a list endpoint, or the whole of one without pages.
async fn listed(client: &Client, path: &str) -> Vec<Value> {
    let path = format!("/api/v1/{path}");
    let first = client.get(&path).await.expect(200);
    if let Value::Array(rows) = first {
        return rows;
    }
    let mut rows: Vec<Value> = Vec::new();
    loop {
        let page = format!("{path}?limit=100&offset={}", rows.len());
        let page = client.get(&page).await.expect(200);
        rows.extend_from_slice(page["items"].as_array().unwrap());
        if rows.len() >= page["total"].as_u64().unwrap() as usize {
            return rows;
        }
    }
}

/// The first 100 rows of a workspace, with nothing to filter or sort.
async fn unfiltered(client: &Client, resource: &str) -> Vec<Value> {
    let page = query(client, resource, json!({"lifecycle": "all", "limit": 100})).await;
    let rows = page["items"].as_array().unwrap().clone();
    assert_eq!(page["total"], rows.len(), "{resource}");
    rows
}

/// Every record as the workspace must show it, and its revision.
struct Reference {
    definition: &'static Definition,
    rows: Vec<Value>,
    revisions: HashMap<String, String>,
}

impl Reference {
    fn new(resource: &str, rows: Vec<Value>) -> Self {
        let revisions = rows.iter();
        let revisions = revisions.map(|row| (id(row).to_owned(), revision(resource, row)));
        Self {
            definition: definition(resource),
            revisions: revisions.collect(),
            rows,
        }
    }

    async fn load(client: &Client, resource: &str) -> Self {
        let rows = match resource {
            "skus" => {
                let rows = listed(client, "skus?lifecycle=all").await;
                let mut reference = Self::new(resource, rows);
                add_stock(client, &mut reference.rows).await;
                return reference;
            }
            "customers" | "suppliers" | "price-lists" | "proformas" => {
                let mut rows = listed(client, resource).await;
                rows.extend(listed(client, &format!("{resource}?archived=true")).await);
                rows
            }
            "invoices" => {
                let mut rows = listed(client, resource).await;
                rows.extend(imported_invoices(client).await);
                rows
            }
            "transfers" => derived(listed(client, resource).await, transfer_columns),
            "picks" => derived(listed(client, resource).await, pick_columns),
            "deliveries" => derived(listed(client, resource).await, delivery_columns),
            "purchase-orders" | "inbound-orders" => {
                let mut rows = listed(client, "purchase-orders").await;
                if resource == "inbound-orders" {
                    rows.retain(|row| {
                        let status = text(&row["status"]);
                        ["on_water", "landed", "received"].contains(&status)
                            && row["is_archive"] == false
                    });
                }
                derived(
                    rows,
                    |row| json!({"is_received": row["status"] == "received"}),
                )
            }
            "sales-orders" => listed(client, "orders").await,
            _ => listed(client, resource).await,
        };
        Self::new(resource, rows)
    }

    fn revisions_of<'a>(&self, rows: impl Iterator<Item = &'a Value>) -> Value {
        let revisions = rows.map(|row| (id(row).to_owned(), json!(self.revisions[id(row)])));
        Value::Object(revisions.collect())
    }
}

/// The stock figures come from a page without conditions: it reads them for its own rows,
/// while a filter reads them for every SKU. Everything else is as `GET /skus` has it.
async fn add_stock(client: &Client, rows: &mut [Value]) {
    let stocked = unfiltered(client, "skus").await;
    assert_eq!(stocked.len(), rows.len());
    let figures = [
        "on_hand",
        "held",
        "on_order",
        "available",
        "below_reorder_min",
        "stock_locations",
    ];
    for row in rows {
        let found = stocked.iter().find(|known| known["id"] == row["id"]);
        *row = merged(row.take(), &pick(found.unwrap(), &figures));
    }
}

/// `GET /invoices` leaves Cin7 imports out; the workspace lists them. Their rows are its own,
/// checked against the invoice itself.
async fn imported_invoices(client: &Client) -> Vec<Value> {
    let mut rows = unfiltered(client, "invoices").await;
    rows.retain(|row| row["is_archive"] == true);
    assert_eq!(rows.len(), 2);
    for row in &rows {
        let path = format!("/api/v1/invoices/{}", id(row));
        let whole = client.get(&path).await.expect(200);
        let whole = whole.as_object().unwrap();
        let mut shared = 0;
        for (field, value) in row.as_object().unwrap() {
            if let Some(known) = whole.get(field) {
                assert_eq!(value, known, "{field}");
                shared += 1;
            }
        }
        assert!(shared > 10, "{shared}");
    }
    rows
}

fn derived(rows: Vec<Value>, columns: impl Fn(&Value) -> Value) -> Vec<Value> {
    rows.into_iter()
        .map(|row| {
            let columns = columns(&row);
            merged(row, &columns)
        })
        .collect()
}

fn transfer_columns(row: &Value) -> Value {
    let lines = row["lines"].as_array().unwrap();
    let quantities = lines.iter().map(|line| {
        let quantity = line["qty_dispatched"].to_string();
        quantity.parse::<Decimal>().unwrap()
    });
    let total: Decimal = quantities.sum();
    let is_closed = ["received", "cancelled"].contains(&text(&row["status"]));
    json!({
        "line_count": lines.len(),
        "total_qty": total.normalize().to_string(),
        "is_closed": is_closed,
    })
}

/// What a pick is for: its kit, or its first line and how many more.
fn pick_columns(row: &Value) -> Value {
    let lines = row["lines"].as_array().unwrap().iter();
    let mut lines: Vec<(&str, &str)> = lines
        .map(|line| (text(&line["sku_our_ref"]), text(&line["sku_name"])))
        .collect();
    lines.sort_by_key(|line| line.0);
    let label = match (row["kit_sku_our_ref"].as_str(), lines.as_slice()) {
        (Some(kit), _) => format!("{kit} — {}", text(&row["kit_sku_name"])),
        (None, []) => text(&row["number"]).to_owned(),
        (None, [(our_ref, name)]) => format!("{our_ref} — {name}"),
        (None, [(our_ref, name), more @ ..]) => {
            format!("{our_ref} — {name} +{} more", more.len())
        }
    };
    let is_closed = ["staged", "cancelled"].contains(&text(&row["status"]));
    json!({"is_closed": is_closed, "item_label": label})
}

fn delivery_columns(row: &Value) -> Value {
    let number = match text(&row["source_type"]) {
        "invoice" => "invoice_number",
        "layby" => "layby_number",
        _ => "so_number",
    };
    let is_closed = ["delivered", "cancelled"].contains(&text(&row["status"]));
    json!({"is_closed": is_closed, "source_number": row[number]})
}

/// Every field sorted both ways, searched for, and under every operator it allows.
fn cases(reference: &Reference) -> Vec<Value> {
    let definition = reference.definition;
    let mut cases = vec![
        json!({}),
        json!({"lifecycle": "archived"}),
        json!({"lifecycle": "all", "limit": 7, "offset": 7}),
        json!({"lifecycle": "all", "offset": 500}),
    ];
    let mut samples = Vec::new();
    for (field, kind) in definition.fields {
        let values = reference.rows.iter();
        let values = values.map(|row| value_of(definition.resource, row, field));
        let values = values.flat_map(|value| match value {
            Value::Null => vec![],
            Value::Array(names) => names,
            value => vec![value],
        });
        let plain = |value: &Value| value.as_str().map_or(value.to_string(), str::to_owned);
        let mut present: Vec<(String, Value)> =
            values.map(|value| (plain(&value), value)).collect();
        present.sort_by(|left, right| left.0.cmp(&right.0));
        present.dedup();
        let resource = definition.resource;
        assert!(
            present.len() > 1,
            "the {resource} dataset does not vary {field}"
        );
        let (sample, value) = present.swap_remove(present.len() / 2);
        if kind.is_text() {
            // An enum is searched as Python writes it, so search for that.
            let shown = match kind {
                Kind::Enum(name) => format!("{name}.{}", sample.to_uppercase()),
                _ => sample.clone(),
            };
            let mut start = shown.clone();
            start.pop();
            let start = format!(" {} ", start.to_uppercase());
            cases.push(json!({"lifecycle": "all", "q": start}));
            cases.push(json!({"q": shown}));
        }
        let sample = match kind {
            Kind::Date => json!(sample[..10]),
            Kind::Boolean => value,
            _ => json!(sample),
        };
        for direction in ["asc", "desc"] {
            let sort = json!({"field": field, "direction": direction});
            cases.push(json!({"lifecycle": "all", "limit": 15, "offset": 5, "sort": sort}));
        }
        let operators: &[&str] = match kind {
            Kind::Text | Kind::TextAny | Kind::Enum(_) => &["eq", "ne", "contains"],
            Kind::Number | Kind::Date => &["eq", "ne", "gt", "gte", "lt", "lte"],
            Kind::Boolean => &["eq", "ne"],
        };
        for operator in operators {
            let condition = json!({"field": field, "operator": operator, "value": sample});
            cases.push(json!({"lifecycle": "all", "filters": [condition]}));
        }
        for operator in ["empty", "not_empty"] {
            let condition = json!({"field": field, "operator": operator, "value": null});
            cases.push(json!({"lifecycle": "all", "filters": [condition]}));
        }
        samples.push((field, sample));
    }
    // Each field with its neighbour, sorted by a third, under both kinds of match.
    let count = samples.len();
    for index in 0..count {
        let neighbour = |back: usize| &samples[(index + count - back) % count];
        let pair = [neighbour(0), neighbour(1)]
            .map(|(field, value)| json!({"field": field, "operator": "eq", "value": value}));
        let sort = json!({"field": neighbour(2).0, "direction": "desc"});
        for matching in ["all", "any"] {
            cases.push(
                json!({"lifecycle": "all", "match": matching, "filters": pair, "sort": sort}),
            );
        }
    }
    cases
}

/// Python also compares each light row with its full record, field by field. Here a light
/// value that differs shows in a filter, a sort or a search of that field.
async fn check_index(resource: &str) {
    let app = TestApp::new().await;
    seed_workspace(&app);
    let owner = app.owner().await;
    let reference = Reference::load(&owner, resource).await;
    let definition = reference.definition;
    let key = &app.state().config().jwt_secret;
    for case in cases(&reference) {
        let result = query(&owner, resource, case.clone()).await;
        let (matching, counts) = answer(definition, &reference.rows, &case);
        let number = |name: &str, default: u64| case[name].as_u64().unwrap_or(default) as usize;
        let page = matching.iter().skip(number("offset", 0));
        let page: Vec<&Value> = page.take(number("limit", 25)).copied().collect();
        let ids =
            |rows: &[&Value]| -> Vec<Value> { rows.iter().map(|row| row["id"].clone()).collect() };
        let items = result["items"].as_array().unwrap();
        assert_eq!(ids(&items.iter().collect::<Vec<_>>()), ids(&page), "{case}");
        assert_eq!(result["total"], matching.len(), "{case}");
        assert_eq!(result["counts"], counts, "{case}");
        let revisions = reference.revisions_of(page.iter().copied());
        assert_eq!(result["revisions"], revisions, "{case}");
        assert_eq!(result["selection_count"], matching.len(), "{case}");
        assert_eq!(result["bulk_available"], definition.has_actions, "{case}");
        if definition.has_actions {
            assert_eq!(result["selection_ids"], json!(ids(&matching)), "{case}");
            let claims = claims(&result["selection_token"], key);
            assert_eq!(claims["ids"], json!(ids(&matching)), "{case}");
            let revisions = reference.revisions_of(matching.iter().copied());
            assert_eq!(claims["revisions"], revisions, "{case}");
        } else {
            // Nothing to act on: no selection is built, signed or loaded.
            assert_eq!(result.get("selection_token"), Some(&Value::Null), "{case}");
            assert_eq!(result["selection_ids"], json!([]), "{case}");
        }
        for (item, row) in items.iter().zip(page) {
            let mut item = item.clone();
            if resource == "price-lists" {
                let count = item.as_object_mut().unwrap().remove("item_count");
                let prices = item["items"].as_array().unwrap().len();
                assert_eq!(count, Some(json!(prices)), "{case}");
            }
            assert_eq!(&item, row, "{case}");
        }
    }
}

#[actix_web::test]
async fn test_light_index_matches_filtering_every_full_response__bills() {
    check_index("bills").await;
}

#[actix_web::test]
async fn test_light_index_matches_filtering_every_full_response__credit_notes() {
    check_index("credit-notes").await;
}

#[actix_web::test]
async fn test_light_index_matches_filtering_every_full_response__customers() {
    check_index("customers").await;
}

#[actix_web::test]
async fn test_light_index_matches_filtering_every_full_response__deliveries() {
    check_index("deliveries").await;
}

#[actix_web::test]
async fn test_light_index_matches_filtering_every_full_response__inbound_orders() {
    check_index("inbound-orders").await;
}

#[actix_web::test]
async fn test_light_index_matches_filtering_every_full_response__invoices() {
    check_index("invoices").await;
}

#[actix_web::test]
async fn test_light_index_matches_filtering_every_full_response__journals() {
    check_index("journals").await;
}

#[actix_web::test]
async fn test_light_index_matches_filtering_every_full_response__laybys() {
    check_index("laybys").await;
}

#[actix_web::test]
async fn test_light_index_matches_filtering_every_full_response__payments() {
    check_index("payments").await;
}

#[actix_web::test]
async fn test_light_index_matches_filtering_every_full_response__picks() {
    check_index("picks").await;
}

#[actix_web::test]
async fn test_light_index_matches_filtering_every_full_response__price_lists() {
    check_index("price-lists").await;
}

#[actix_web::test]
async fn test_light_index_matches_filtering_every_full_response__proformas() {
    check_index("proformas").await;
}

#[actix_web::test]
async fn test_light_index_matches_filtering_every_full_response__purchase_orders() {
    check_index("purchase-orders").await;
}

#[actix_web::test]
async fn test_light_index_matches_filtering_every_full_response__quotes() {
    check_index("quotes").await;
}

#[actix_web::test]
async fn test_light_index_matches_filtering_every_full_response__repeating_invoices() {
    check_index("repeating-invoices").await;
}

#[actix_web::test]
async fn test_light_index_matches_filtering_every_full_response__returns() {
    check_index("returns").await;
}

#[actix_web::test]
async fn test_light_index_matches_filtering_every_full_response__sales_orders() {
    check_index("sales-orders").await;
}

#[actix_web::test]
async fn test_light_index_matches_filtering_every_full_response__skus() {
    check_index("skus").await;
}

#[actix_web::test]
async fn test_light_index_matches_filtering_every_full_response__suppliers() {
    check_index("suppliers").await;
}

#[actix_web::test]
async fn test_light_index_matches_filtering_every_full_response__transfers() {
    check_index("transfers").await;
}

#[actix_web::test]
async fn test_costs_stay_hidden_from_a_role_without_cost_access() {
    let app = TestApp::new().await;
    seed_workspace(&app);
    let warehouse = app.staff("index-wh@example.com", "warehouse").await;
    for resource in ["skus", "transfers"] {
        let reference = Reference::load(&warehouse, resource).await;
        let body = json!({"lifecycle": "all", "limit": 100});
        let result = query(&warehouse, resource, body).await;
        let by_id = |rows: &[Value]| -> HashMap<String, Value> {
            let rows = rows.iter();
            rows.map(|row| (id(row).to_owned(), row.clone())).collect()
        };
        let items = result["items"].as_array().unwrap();
        assert_eq!(by_id(items), by_id(&reference.rows));
        let revisions = reference.revisions_of(reference.rows.iter());
        assert_eq!(result["revisions"], revisions);
        for item in items {
            if resource == "skus" {
                assert_eq!(item.get("average_unit_cost_zar"), Some(&Value::Null));
                continue;
            }
            for line in item["lines"].as_array().unwrap() {
                assert_eq!(line.get("unit_cost_zar"), Some(&Value::Null));
            }
        }
    }
}

/// The length of the longest list of IDs in any statement: values the app bound, or their
/// places in a statement of Python's. Python's test counts the IDs given to `list_by_ids`.
fn longest_id_list(statements: &[String]) -> usize {
    let is_id = |part: &str| {
        let part = part.trim().trim_matches(['"', '\'']);
        part.parse::<Uuid>().is_ok() || (part.starts_with('$') && part.ends_with("::UUID"))
    };
    let lists = statements
        .iter()
        .flat_map(|text| text.split(['(', ')', '[', ']']));
    let lengths = lists.map(|list| list.split(',').filter(|part| is_id(part)).count());
    lengths.max().unwrap_or_default()
}

#[actix_web::test]
async fn test_only_the_page_and_the_reviewed_records_are_loaded_in_full() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let rows = (0..501).map(|i| json!({"name": format!("Index page {i:03}")}));
    insert_all(&app, "customers", rows.collect());
    app.take_statements();
    let found = query(&owner, "customers", json!({"q": "Index page", "limit": 10})).await;
    assert_eq!(found["total"], 501);
    assert_eq!(longest_id_list(&app.take_statements()), 10);
    let ids: Vec<&Value> = found["items"].as_array().unwrap()[..3]
        .iter()
        .map(|row| &row["id"])
        .collect();
    let body = json!({"ids": ids, "action": "archive", "revisions": found["revisions"]});
    let review = owner
        .post(&format!("{WORKSPACES}/customers/preflight"), body)
        .await;
    assert_eq!(review.expect(200)["eligible_count"], 3);
    assert_eq!(longest_id_list(&app.take_statements()), 3);
}

/// Sales orders take no workspace actions, so a query under the 500-row selection limit still
/// loads just its page in full and signs no selection.
#[actix_web::test]
async fn test_a_read_only_workspace_loads_only_the_page() {
    let app = TestApp::new().await;
    seed_workspace(&app);
    let owner = app.owner().await;
    app.take_statements();
    let body = json!({"lifecycle": "all", "limit": 2});
    let found = query(&owner, "sales-orders", body).await;
    let total = found["total"].as_i64().unwrap();
    assert!(2 < total && total <= 500, "{total}");
    assert_eq!(longest_id_list(&app.take_statements()), 2);
    assert_eq!(found.get("selection_token"), Some(&Value::Null));
    assert_eq!(found["selection_ids"], json!([]));
    assert_eq!(found["selection_count"], found["total"]);
    assert_eq!(found["bulk_available"], false);
}

/// Python also checks what `workspace_price_digests` returns: here its type says so, and
/// `parties::a_price_digest_is_the_hash_of_the_whole_list` its value.
#[actix_web::test]
async fn test_price_list_rows_count_prices_and_notice_price_changes() {
    const ODD_REF: &str = "A \"quoted\" 🛋\\é\u{7f}";
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let skus = ["INDEX-PRICE-A", "INDEX-PRICE-B"].map(|our_ref| {
        json!({"our_ref": our_ref, "our_barcode": our_ref, "name": our_ref, "design": our_ref,
               "fabric": our_ref})
    });
    let skus = insert_all(&app, "skus", skus.to_vec());
    let body = json!({"name": "Index prices"});
    let created = owner.post("/api/v1/price-lists", body).await.expect(201);
    let path = format!("/api/v1/price-lists/{}", id(&created));
    let put = async |sku_id: &str, price: &str| {
        let body = json!({"sku_id": sku_id, "unit_ex_vat": price});
        owner.put(&format!("{path}/items"), body).await.expect(200);
    };
    let restored = async || owner.get(&path).await.expect(200);
    // The number of prices and the revision, from a page that leaves the prices out.
    let look = async || {
        let body = json!({"q": "Index prices", "include_items": false});
        let page = query(&owner, "price-lists", body).await;
        let row = &page["items"][0];
        assert_eq!(row["items"], json!([]));
        let revision = text(&page["revisions"][id(row)]).to_owned();
        (row["item_count"].as_i64().unwrap(), revision)
    };

    let mut seen = vec![look().await];
    put(&skus[0], "10.00").await;
    seen.push(look().await);
    put(&skus[0], "11.00").await;
    seen.push(look().await);
    put(&skus[1], "5.00").await;
    seen.push(look().await);
    let removed = owner.delete(&format!("{path}/items/{}", skus[0])).await;
    removed.expect(200);
    seen.push(look().await);
    let counts: Vec<i64> = seen.iter().map(|(count, _)| *count).collect();
    assert_eq!(counts, [0, 1, 1, 2, 1]);
    let mut revisions: Vec<String> = seen.into_iter().map(|(_, revision)| revision).collect();
    let last = revisions.last().unwrap().clone();
    revisions.sort();
    revisions.dedup();
    assert_eq!(revisions.len(), counts.len());
    // References participate in the legacy revision even when no price timestamp changes.
    app.sql(
        "UPDATE skus SET our_ref = $2 WHERE id = $1::uuid",
        &[&skus[1], ODD_REF],
    );
    let (_, renamed) = look().await;
    assert_ne!(renamed, last);
    assert_eq!(renamed, revision("price-lists", &restored().await));
    // A weighted cost crossing the half-cent boundary changes the revision as well.
    let location = app.location_id(&owner, "Kramerville").await;
    let stock = json!({"sku_id": skus[1], "location_id": location, "on_hand": "2.5",
                       "unit_cost_zar": "5.005"});
    insert(&app, "location_stock", stock);
    let (_, costly) = look().await;
    assert_ne!(costly, renamed);
    let list = restored().await;
    assert_eq!(list["items"][0]["below_average_cost"], true);
    assert_eq!(costly, revision("price-lists", &list));
    let body = json!({"action": "archive", "ids": [created["id"]],
                      "revisions": {id(&created): renamed}});
    let review = owner
        .post(&format!("{WORKSPACES}/price-lists/preflight"), body)
        .await;
    assert_eq!(review.expect(200)["blocked_count"], 1);
    // A frontend that reads the prices from the row still gets them by default.
    let full = query(&owner, "price-lists", json!({"q": "Index prices"})).await;
    let prices = full["items"][0]["items"].as_array().unwrap();
    assert_eq!(prices.len(), 1);
    assert_eq!(prices[0]["our_ref"], ODD_REF);
    assert_eq!(prices[0]["unit_ex_vat"], "5.00");
}

#[actix_web::test]
async fn test_another_business_is_not_indexed_or_loaded() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let other = app.add_team("index-other-org");
    for (resource, table, name) in [
        ("price-lists", "price_lists", "Index foreign list"),
        ("suppliers", "suppliers", "Index foreign supplier"),
    ] {
        let foreign = insert(&app, table, json!({"team_id": other, "name": name}));
        let found = query(&owner, resource, json!({"q": "Index foreign"})).await;
        assert_eq!(found["total"], 0, "{resource}");
        // Asked for by ID it is not there either, and its name stays out of the answer.
        let body = json!({"ids": [foreign], "action": "archive"});
        let path = format!("{WORKSPACES}/{resource}/preflight");
        let review = owner.post(&path, body).await.expect(200);
        assert_eq!(review["eligible"], json!([]), "{resource}");
        assert_eq!(review["blocked"][0]["label"], "Unavailable record");
        assert_eq!(
            review["blocked"][0]["reason"],
            "Record is no longer available"
        );
        assert!(!review.to_string().contains(name));
    }
}

#[actix_web::test]
async fn test_administrative_workspace_matches_directory_response() {
    for resource in ["accounts", "locations", "roles", "users"] {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        if resource == "users" {
            app.create_staff("member@index.example.com", "buyer");
            let home = app.add_team("index-home");
            let visitor = json!({
                "team_id": home,
                "email": "guest@INDEX.EXAMPLE.COM",
                "display_name": "Guest",
                "password_hash": "fixture",
                "role": "owner",
                "is_disabled": false,
                "token_version": 0,
            });
            let visitor = insert(&app, "users", visitor);
            let membership = json!({
                "user_id": visitor,
                "team_id": app.team_id(),
                "role": "buyer",
                "is_legacy_home": false,
                "is_disabled": true,
                "permission_source": "legacy",
            });
            insert(&app, "memberships", membership);
        }
        let reference = Reference::load(&owner, resource).await;
        if resource == "users" {
            let emails = reference.rows.iter().map(|row| text(&row["email"]));
            assert!(
                emails
                    .into_iter()
                    .any(|email| email == "guest@index.example.com")
            );
        }
        let everything = reference.revisions_of(reference.rows.iter());
        for (field, _) in reference.definition.fields {
            let sort = json!({"field": field, "direction": "desc"});
            let body = json!({"lifecycle": "all", "limit": 2, "sort": sort});
            let result = query(&owner, resource, body.clone()).await;
            let (matching, counts) = answer(reference.definition, &reference.rows, &body);
            assert_eq!(result["items"], json!(matching[..2]), "{resource} {field}");
            assert_eq!(result["counts"], counts, "{resource} {field}");
            let ids: Vec<&Value> = matching.iter().map(|row| &row["id"]).collect();
            assert_eq!(result["selection_ids"], json!(ids), "{resource} {field}");
            let key = &app.state().config().jwt_secret;
            let claims = claims(&result["selection_token"], key);
            assert_eq!(claims["actor"], owner_id(&app));
            assert_eq!(claims["revisions"], everything, "{resource} {field}");
        }
    }
}

/// `photo_version` and `line_count` joined these rows later: they are shown, but clients can
/// already hold a signed selection, so the revision is still that of the row without them.
#[actix_web::test]
async fn test_display_projections_keep_existing_revision_hashes() {
    let app = TestApp::new().await;
    seed_workspace(&app);
    let owner = app.owner().await;
    for (resource, table, field) in [
        ("skus", "skus", "photo_version"),
        ("deliveries", "deliveries", "line_count"),
    ] {
        let look = async || {
            let body = json!({"lifecycle": "all", "limit": 1});
            let page = query(&owner, resource, body).await;
            let row = page["items"][0].clone();
            let revision = page["revisions"][id(&row)].clone();
            (row, revision)
        };
        let (row, before) = look().await;
        assert!(row.get(field).is_some(), "{resource}");
        let reference = Reference::load(&owner, resource).await;
        // `revision` takes the field out first.
        assert_eq!(before, reference.revisions[id(&row)], "{resource}");
        let later = format!(
            "UPDATE {table} SET updated_at = updated_at + interval '1 second' WHERE id = $1::uuid"
        );
        app.sql(&later, &[id(&row)]);
        let (edited, after) = look().await;
        assert_eq!(edited["id"], row["id"]);
        assert_ne!(after, before, "{resource}");
    }
}
