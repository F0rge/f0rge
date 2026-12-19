//! Read-only record workspaces for the document lists, history, audit and bin pages.
//!
//! Each workspace must list exactly what its GET endpoint pages through for the same viewer:
//! same rows, same fields, the same cost masking and the same audit visibility.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{TimeDelta, TimeZone, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, TestApp,
    factories::{
        record_workspace::query,
        rows::{insert, owner_id},
        values::{day, text},
        workspace_data::{add_rows, add_unchecked_rows, cycle, merged, seed_workspace},
        workspace_registry::{DEFINITIONS, Definition, Kind, definition},
        workspace_rules::{casefold, issue_token},
    },
};

const ENDPOINTS: [(&str, &str); 11] = [
    ("sales-orders", "/api/v1/orders"),
    ("laybys", "/api/v1/laybys"),
    ("returns", "/api/v1/returns"),
    ("credit-notes", "/api/v1/credit-notes"),
    ("purchase-orders", "/api/v1/purchase-orders"),
    ("journals", "/api/v1/journals"),
    ("audit-events", "/api/v1/audit/events"),
    ("stock-by-bin", "/api/v1/stock/by-bin"),
    ("sales-history", "/api/v1/history/sales"),
    ("purchase-history", "/api/v1/history/purchases"),
    ("supplier-prices", "/api/v1/supplier-prices"),
];

/// Each report page's default sort (the frontend's `defaultSort`). Rows that tie on it keep
/// the endpoint's own SQL order, so the two list in the same order.
fn default_sort(resource: &str) -> Value {
    let (field, direction) = match resource {
        "audit-events" => ("at", "desc"),
        "stock-by-bin" => ("location_name", "asc"),
        "sales-history" | "purchase-history" => ("issue_date", "desc"),
        "supplier-prices" => ("supplier_name", "asc"),
        _ => return Value::Null,
    };
    json!({"field": field, "direction": direction})
}

// The journals that touch Inventory. The first needs stock.cost.view, the second does not.
const COST_JOURNAL: &str = "Report cost of sales";
const BILL_JOURNAL: &str = "Report supplier bill";

const ROLES: [&str; 3] = ["owner", "buyer", "warehouse"];

/// Owner: every permission. Buyer: costs, not other people's MCP activity. Warehouse: neither.
struct Viewers {
    owner: Client,
    buyer: Client,
    warehouse: Client,
}

impl Viewers {
    fn get(&self, role: &str) -> &Client {
        match role {
            "owner" => &self.owner,
            "buyer" => &self.buyer,
            _ => &self.warehouse,
        }
    }
}

/// Python's `reports` fixture.
async fn reports() -> (TestApp, Viewers) {
    let app = TestApp::new().await;
    let viewers = Viewers {
        owner: app.owner().await,
        buyer: app.staff("reports-buyer@example.com", "buyer").await,
        warehouse: app.staff("reports-wh@example.com", "warehouse").await,
    };
    seed_workspace(&app);
    let members = ["reports-buyer@example.com", "reports-wh@example.com"];
    seed_reports(
        &app,
        48,
        &members.map(|email| app.person(email).to_string()),
    );
    (app, viewers)
}

/// `n` rows for each report: imported sales and purchase lines, bin stock, supplier prices,
/// books events, unit cost changes and MCP activity by the owner and each member.
fn seed_reports(app: &TestApp, n: usize, members: &[String]) {
    let owner = owner_id(app);
    let add = |table: &str, count: usize, row: &dyn Fn(usize) -> Value| {
        add_rows(app, table, (0..count).map(row).collect())
    };
    let suppliers = add(
        "suppliers",
        2,
        &|i| json!({"name": format!("Report supplier {i}"), "default_currency": cycle(&["Z", "U"], i)}),
    );
    let customers = add(
        "customers",
        3,
        &|i| json!({"name": format!("Report customer {i}")}),
    );
    let skus = add("skus", 4.max(n / 10), &|i| {
        json!({
            "our_ref": format!("RPT-{i:05}"),
            "our_barcode": format!("700{i:05}"),
            "name": format!("Report sku {i}"),
            "design": format!("Report design {i}"),
            "fabric": "f",
            "is_archived": i % 7 == 0,
        })
    });
    let locations = add(
        "locations",
        2,
        &|i| json!({"name": format!("Report store {i}"), "type": "warehouse"}),
    );
    let bins = add("location_bins", 4, &|i| {
        json!({"location_id": locations[i % 2], "code": format!("R{i}"), "row_code": "R",
               "bay": i + 1, "level": 1})
    });
    add("bin_stock", n.min(4 * skus.len()), &|i| {
        json!({"sku_id": skus[i % skus.len()], "bin_id": bins[i / skus.len() % 4],
               "on_hand": cycle(&["2.5", "3", "0"], i)})
    });
    add("sku_supplier_prices", n.min(2 * skus.len()), &|i| {
        json!({
            "sku_id": skus[i % skus.len()],
            "supplier_id": suppliers[i / skus.len() % 2],
            "supplier_sku": cycle(&[Value::Null, json!(format!("S{i}"))], i),
            "latest_price": cycle(&[Value::Null, json!("12.5000")], i),
            "fixed_price": cycle(&[json!("9.0000"), Value::Null, json!("1.2500")], i),
        })
    });
    let invoices = add("tax_invoices", 1.max(n / 4), &|i| {
        json!({
            "invoice_number": format!("RPT-INV-{i:05}"),
            "customer_id": customers[i % 3],
            "issue_date": day(-(i as i64 % 30)),
            "subtotal_ex_vat": 10,
            "vat_amount": "1.5",
            "total_inc_vat": "11.5",
            "vat_rate": "0.15",
            "is_archive": true,
        })
    });
    let credit_notes = add("archive_credit_notes", 1.max(n / 8), &|i| {
        let mut choices = vec![Value::Null];
        choices.extend(customers.iter().map(|customer| json!(customer)));
        json!({
            "document_number": format!("RPT-ACN-{i:05}"),
            "customer_id": cycle(&choices, i),
            "issue_date": day(-(i as i64 % 9)),
            "subtotal_ex_vat": 5,
            "vat_amount": "0.75",
            "total_inc_vat": "5.75",
        })
    });
    let bills = add("bills", 1.max(n / 4), &|i| {
        json!({
            "bill_number": format!("RPT-BILL-{i:05}"),
            "supplier_id": suppliers[i % 2],
            "supplier_ref": cycle(&[String::new(), format!("PI-{i}")], i),
            "issue_date": day(-(i as i64 % 20)),
            "currency": cycle(&["ZAR", "USD"], i),
            "fx_to_zar": 1,
            "fx_rate_known": i % 3 != 0,
            "amount_foreign": 100,
            "amount_zar": 100,
            "is_archive": true,
            "cin7_source_payload": cycle(&[Value::Null, json!({"format": "cin7-prepared-v1"})], i / 2),
        })
    });
    add("invoice_lines", n, &|i| {
        json!({
            "invoice_id": invoices[i % invoices.len()],
            "sku_id": cycle(&[Value::Null, json!(skus[i % skus.len()])], i),
            "description": format!("Report sold {i}"),
            "qty": 1 + i % 3,
            "unit_ex_vat": 10,
            "ex_vat": 10,
            "vat_amount": "1.5",
            "inc_vat": "11.5",
        })
    });
    add("archive_credit_note_lines", 1.max(n / 4), &|i| {
        json!({
            "credit_note_id": credit_notes[i % credit_notes.len()],
            "sku_id": skus[i % skus.len()],
            "description": format!("Report credited {i}"),
            "qty": "0.5",
            "ex_vat": 5,
            "vat_amount": "0.75",
            "inc_vat": "5.75",
        })
    });
    add("bill_lines", n, &|i| {
        json!({
            "bill_id": bills[i % bills.len()],
            "description": format!("Report bought {i}"),
            "qty": "2.5",
            "unit_amount": "40.10",
            "amount_foreign": "100.25",
            "sort_order": i,
        })
    });
    let minutes = |day: u32, i: usize| {
        let start = Utc.with_ymd_and_hms(2026, 11, day, 0, 0, 0).unwrap();
        json!(start + TimeDelta::minutes(i as i64))
    };
    let documents = ["invoice", "bill", "payment", "journal", "bank_import"];
    add("books_events", n, &|i| {
        json!({
            "document_type": cycle(&documents, i),
            "document_id": Uuid::new_v4(),
            "action": cycle(&["created", "posted", "voided", "updated"], i),
            "actor_user_id": cycle(&[Value::Null, json!(owner)], i),
            "created_at": minutes(1, i),
        })
    });
    let sources = [
        "land",
        "receive",
        "correction",
        "opening",
        "stocktake",
        "adjustment",
        "import",
        "return",
        "layby",
        "sales_order",
        "storefront",
        "till_pick",
        "till",
    ];
    add("unit_cost_audit", 1.max(n / 4), &|i| {
        json!({"sku_id": skus[i % skus.len()], "new_cost_zar": "55.5", "changed_by_user_id": owner,
               "source": cycle(&sources, i)})
    });
    // Both posted today.
    for (kind, memo, debit, credit) in [
        ("invoice", COST_JOURNAL, "5000", "1300"),
        ("bill", BILL_JOURNAL, "1300", "2100"),
    ] {
        let lines = [(account(app, debit), true), (account(app, credit), false)];
        journal(app, kind, memo, "41.30", &lines);
    }
    for user_id in [&owner].into_iter().chain(members) {
        let name = format!("Report token {}", &user_id[..4]);
        let token = json!({"user_id": user_id, "name": name, "suffix": "abcd", "version": 1,
                           "expires_at": "2027-01-01T00:00:00Z"});
        let token = add_rows(app, "mcp_tokens", vec![token]).remove(0);
        let activity = |i: usize, day: u32, more: Value| {
            let row = json!({"user_id": user_id, "token_id": token, "token_name": name,
                             "source": "mcp", "result": "success", "occurred_at": minutes(day, i)});
            merged(row, &more)
        };
        add("mcp_token_activity", 1.max(n / 8), &|i| {
            activity(i, 2, json!({"action": "used"}))
        });
        add("mcp_action_activity", 1.max(n / 8), &|i| {
            let source = cycle(&["mcp", "firstout"], i);
            activity(
                i,
                3,
                json!({"source": source, "action": "read", "action_name": "transfers_list"}),
            )
        });
    }
}

/// The home business's account with this code.
fn account(app: &TestApp, code: &str) -> String {
    let id = app.value(
        "SELECT to_jsonb(id) AS value FROM accounts WHERE code = $1 AND team_id = $2::uuid",
        &[code, &app.team_id().to_string()],
    );
    text(&id).to_owned()
}

/// A journal of today with one amount on a debit and a credit line: (account, is debit).
fn journal(
    app: &TestApp,
    kind: &str,
    memo: &str,
    amount: &str,
    lines: &[(String, bool)],
) -> String {
    let entry = json!({"document_type": kind, "document_id": Uuid::new_v4(), "memo": memo,
                       "entry_date": day(0)});
    let entry = add_rows(app, "journal_entries", vec![entry]).remove(0);
    let lines = lines.iter().map(|(account, debit)| {
        let (debit, credit) = if *debit { (amount, "0") } else { ("0", amount) };
        json!({"entry_id": entry, "account_id": account, "debit_zar": debit, "credit_zar": credit})
    });
    add_rows(app, "journal_lines", lines.collect());
    entry
}

/// Every row of a list, page by page, in its order. `page` gets the offset.
async fn every_row(resource: &str, mut page: impl AsyncFnMut(usize) -> Value) -> Vec<Value> {
    let mut rows: Vec<Value> = Vec::new();
    loop {
        let found = page(rows.len()).await;
        let items = found["items"].as_array().unwrap();
        if items.is_empty() {
            assert_eq!(found["total"], rows.len(), "{resource}");
            let ids: BTreeSet<&str> = rows.iter().map(|row| text(&row["id"])).collect();
            assert_eq!(ids.len(), rows.len(), "{resource} repeats a row");
            return rows;
        }
        rows.extend_from_slice(items);
    }
}

async fn endpoint_rows(client: &Client, resource: &str) -> Vec<Value> {
    let path = ENDPOINTS.iter().find(|(name, _)| *name == resource);
    let path = path.unwrap().1;
    every_row(resource, async |offset| {
        let page = format!("{path}?limit=100&offset={offset}");
        client.get(&page).await.expect(200)
    })
    .await
}

async fn workspace_rows(client: &Client, resource: &str, sort: &Value) -> Vec<Value> {
    every_row(resource, async |offset| {
        let body = json!({"lifecycle": "all", "limit": 100, "offset": offset, "sort": sort});
        let page = query(client, resource, body).await;
        // Read-only: nothing to select, so no selection is built or signed.
        assert_eq!(
            page.get("selection_token"),
            Some(&Value::Null),
            "{resource}"
        );
        assert_eq!(page["selection_ids"], json!([]), "{resource}");
        assert_eq!(page["bulk_available"], false, "{resource}");
        assert_eq!(page["counts"]["active"], page["total"], "{resource}");
        page
    })
    .await
}

fn ids(rows: &[Value]) -> Vec<&str> {
    rows.iter().map(|row| text(&row["id"])).collect()
}

fn values<'a>(rows: &'a [Value], field: &str) -> BTreeSet<&'a str> {
    let values = rows.iter().filter_map(|row| row[field].as_str());
    values.collect()
}

#[actix_web::test]
async fn test_each_read_only_workspace_lists_its_endpoint_rows_per_viewer() {
    let (_app, viewers) = reports().await;
    let mut seen: BTreeMap<(&str, &str), Vec<Value>> = BTreeMap::new();
    for role in ROLES {
        let client = viewers.get(role);
        for (resource, _) in ENDPOINTS {
            let listed = endpoint_rows(client, resource).await;
            let sort = default_sort(resource);
            let workspace = workspace_rows(client, resource, &sort).await;
            assert!(!listed.is_empty(), "{role} {resource}");
            if resource == "sales-history" {
                // It orders lines only by document, so only the documents' order is compared.
                let order = |rows: &[Value]| -> Vec<Value> {
                    let keys = rows.iter();
                    keys.map(|row| json!([row["issue_date"], row["document_number"]]))
                        .collect()
                };
                assert_eq!(order(&workspace), order(&listed), "{role} {resource}");
            } else if !sort.is_null() {
                assert_eq!(ids(&workspace), ids(&listed), "{role} {resource}");
            }
            let mut plain = workspace.clone();
            if resource == "purchase-orders" {
                // The one column a workspace adds to its endpoint's answer.
                for row in &mut plain {
                    let added = row.as_object_mut().unwrap().remove("is_received");
                    assert!(added.is_some(), "{role}");
                }
            }
            let by_id = |rows: &[Value]| -> BTreeMap<String, Value> {
                let rows = rows.iter();
                rows.map(|row| (text(&row["id"]).to_owned(), row.clone()))
                    .collect()
            };
            assert_eq!(by_id(&plain), by_id(&listed), "{role} {resource}");
            seen.insert((role, resource), workspace);
        }
    }
    // The dataset exercises the per-viewer differences the parity above held.
    for (resource, fields) in [
        (
            "purchase-history",
            &["unit_amount", "amount_foreign", "bill_amount_zar"][..],
        ),
        ("supplier-prices", &["latest_price", "fixed_price"]),
    ] {
        for (role, masked) in [("owner", false), ("buyer", false), ("warehouse", true)] {
            let hidden = seen[&(role, resource)].iter().all(|row| {
                let mut costs = fields.iter();
                costs.all(|field| row.get(*field) == Some(&Value::Null))
            });
            assert_eq!(hidden, masked, "{role} {resource}");
        }
    }
    let memos = |role| values(&seen[&(role, "journals")], "memo");
    assert!(memos("owner").contains(COST_JOURNAL) && memos("owner").contains(BILL_JOURNAL));
    assert_eq!(memos("owner"), memos("buyer"));
    let mut without_costs = memos("owner");
    without_costs.remove(COST_JOURNAL);
    assert_eq!(memos("warehouse"), without_costs);
    let sources = |role| values(&seen[&(role, "audit-events")], "source");
    let all = BTreeSet::from(["books", "cost", "mcp"]);
    assert_eq!(sources("owner"), all);
    assert_eq!(sources("buyer"), all);
    assert_eq!(sources("warehouse"), BTreeSet::from(["books", "mcp"]));
    let mcp = |role| {
        let events = seen[&(role, "audit-events")].iter();
        events.filter(|row| row["source"] == "mcp").count()
    };
    // Each of the three users has the same activity; only users.manage sees everyone's.
    assert!(mcp("buyer") > 0);
    assert_eq!(mcp("owner"), 3 * mcp("buyer"));
    assert_eq!(mcp("owner"), 3 * mcp("warehouse"));
}

#[actix_web::test]
async fn test_masked_costs_and_hidden_events_cannot_be_filtered_for() {
    let (_app, viewers) = reports().await;
    for (resource, field, operator, value) in [
        ("supplier-prices", "latest_price", "not_empty", Value::Null),
        ("supplier-prices", "fixed_price", "gt", json!(0)),
        ("purchase-history", "unit_amount", "not_empty", Value::Null),
        ("purchase-history", "bill_amount_zar", "gte", json!(0)),
        ("audit-events", "source", "eq", json!("cost")),
    ] {
        let filters = json!([{"field": field, "operator": operator, "value": value}]);
        let body = json!({"lifecycle": "all", "filters": filters});
        let seen = query(&viewers.owner, resource, body.clone()).await;
        assert!(seen["total"].as_i64().unwrap() > 0, "{resource} {field}");
        let hidden = query(&viewers.warehouse, resource, body).await;
        assert_eq!(hidden["total"], 0, "{resource} {field}");
    }
    let sort = json!({"field": "latest_price", "direction": "desc"});
    let body = json!({"sort": sort, "limit": 100});
    let page = query(&viewers.warehouse, "supplier-prices", body).await;
    let rows = page["items"].as_array().unwrap();
    assert!(!rows.is_empty());
    for row in rows {
        assert_eq!(row.get("latest_price"), Some(&Value::Null));
    }
}

/// Without stock.cost.view a journal that moves stock at cost is left out of the list, the
/// report and its CSV, the workspace and its search, and is not found by id.
#[actix_web::test]
async fn test_journals_follow_cost_visibility_on_every_read() {
    let (_app, viewers) = reports().await;
    let listed = endpoint_rows(&viewers.owner, "journals").await;
    let id_of = |memo: &str| {
        let found = listed.iter().find(|row| row["memo"] == memo);
        text(&found.unwrap()["id"]).to_owned()
    };
    let (cost, bill) = (id_of(COST_JOURNAL), id_of(BILL_JOURNAL));
    let window = format!("from={0}&to={0}", day(0));
    for (role, visible) in [("owner", true), ("buyer", true), ("warehouse", false)] {
        let client = viewers.get(role);
        let report = client
            .get(&format!("/api/v1/reports/journals?{window}"))
            .await
            .expect(200);
        let csv = client
            .get(&format!("/api/v1/reports/journals/csv?{window}"))
            .await;
        assert_eq!(csv.status(), 200, "{role}: {}", csv.text());
        let found = endpoint_rows(client, "journals").await;
        assert_eq!(
            ids(&found).contains(&cost.as_str()),
            visible,
            "{role}: list"
        );
        let status = async |id: &str| client.get(&format!("/api/v1/journals/{id}")).await.status();
        assert_eq!(
            status(&cost).await,
            if visible { 200 } else { 404 },
            "{role}"
        );
        assert_eq!(status(&bill).await, 200, "{role}");
        let entries = report["entries"].as_array().unwrap();
        let reported = values(entries, "memo").contains(COST_JOURNAL);
        assert_eq!(reported, visible, "{role}: report");
        assert_eq!(csv.text().contains(COST_JOURNAL), visible, "{role}: CSV");
        let found = workspace_rows(client, "journals", &Value::Null).await;
        assert_eq!(
            ids(&found).contains(&cost.as_str()),
            visible,
            "{role}: workspace"
        );
        let search = query(client, "journals", json!({"q": COST_JOURNAL})).await;
        assert_eq!(search["total"], i64::from(visible), "{role}: search");
    }
}

/// Only this business's Inventory lines make a journal need cost access. Python's test
/// database has no row-level security and asks `moves_stock_at_cost` itself; here the same
/// rows are there, written without foreign keys.
#[actix_web::test]
async fn test_another_business_journals_do_not_change_which_journals_are_hidden() {
    let (app, viewers) = reports().await;
    let other = app.add_team("journals-other-org");
    let theirs = json!({"team_id": other, "code": "1300", "name": "Their inventory", "type": "asset",
                        "tax_treatment": "none", "is_bank": false, "is_system": false,
                        "is_archived": false});
    let theirs = add_rows(&app, "accounts", vec![theirs]).remove(0);
    let ours = [
        (account(&app, "5000"), true),
        (account(&app, "1100"), false),
    ];
    let plain = journal(&app, "manual", "Report plain journal", "7.00", &ours);
    let foreign = json!({"team_id": other, "document_type": "manual", "document_id": Uuid::new_v4(),
                         "memo": "Their stock journal", "entry_date": day(0)});
    let foreign = add_rows(&app, "journal_entries", vec![foreign]).remove(0);
    let line = |entry: &str, debit: i64, credit: i64| {
        json!({"team_id": other, "entry_id": entry, "account_id": theirs, "debit_zar": debit,
               "credit_zar": credit})
    };
    add_rows(
        &app,
        "journal_lines",
        vec![line(&foreign, 7, 0), line(&foreign, 0, 7)],
    );
    // A stray line of theirs on our journal, on their Inventory account: it must not make our
    // journal need cost access.
    add_unchecked_rows(&app, "journal_lines", vec![line(&plain, 7, 0)]);

    let client = &viewers.warehouse;
    let workspace = workspace_rows(client, "journals", &Value::Null).await;
    assert!(values(&workspace, "memo").contains("Report plain journal"));
    assert!(!values(&workspace, "memo").contains("Their stock journal"));
    let listed = endpoint_rows(client, "journals").await;
    assert!(values(&listed, "memo").contains("Report plain journal"));
    client
        .get(&format!("/api/v1/journals/{plain}"))
        .await
        .expect(200);
    client
        .get(&format!("/api/v1/journals/{foreign}"))
        .await
        .expect(404);
}

#[actix_web::test]
async fn test_read_only_workspaces_take_no_actions_and_need_a_sign_in() {
    const UNSUPPORTED: &str = "This action is not supported for these records";
    let app = TestApp::new().await;
    let owner = app.owner().await;
    insert(
        &app,
        "roles",
        json!({"name": "Workspace nothing", "slug": "workspace-nothing", "is_system": false,
               "is_owner_preset": false}),
    );
    let nobody = app
        .staff("workspace-nothing@example.com", "workspace-nothing")
        .await;
    for (resource, _) in ENDPOINTS {
        let path = |step: &str| format!("/api/v1/record-workspaces/{resource}/{step}");
        // No permission is needed to read, and nothing is ever archived.
        let page = query(&nobody, resource, json!({"lifecycle": "all"})).await;
        assert_eq!(page["counts"]["archived"], 0, "{resource}");
        assert_eq!(page["bulk_available"], false, "{resource}");

        let record = Uuid::new_v4().to_string();
        let body = json!({"action": "archive", "ids": [record]});
        let response = owner.post(&path("preflight"), body).await;
        assert_eq!(response.status(), 400, "{resource}: {}", response.text());
        assert_eq!(response.detail(), UNSUPPORTED, "{resource}");
        // Even a validly signed preflight cannot run an action the resource does not have.
        let claims = json!({"action": "archive", "patch": null, "ids": [record],
                            "revisions": {record.as_str(): "x"}});
        let token = issue_token(&app, "preflight", resource, &owner_id(&app), claims);
        let body = json!({"preflight_token": token, "request_id": Uuid::new_v4()});
        let response = owner.post(&path("execute"), body).await;
        assert_eq!(response.status(), 400, "{resource}: {}", response.text());
        assert_eq!(response.detail(), UNSUPPORTED, "{resource}");
        let anonymous = app.anonymous().post(&path("query"), json!({})).await;
        assert_eq!(anonymous.status(), 401, "{resource}: {}", anonymous.text());
    }
}

/// The records of the other business that the documents below point at.
struct Parties {
    customer: String,
    location: String,
    supplier: String,
    invoice: String,
}

/// A sales order, layby, return, credit note and purchase order on those records: their
/// resource, table and row.
fn documents(
    app: &TestApp,
    team_id: Uuid,
    prefix: &str,
    parties: &Parties,
) -> Vec<(&'static str, &'static str, Value)> {
    let money = json!({"team_id": team_id, "subtotal_ex_vat": 1, "vat_amount": 0,
                       "total_inc_vat": 1, "vat_rate": 0});
    let owner = owner_id(app);
    let order = json!({
        "so_number": format!("{prefix}-SO"),
        "customer_id": parties.customer,
        "location_id": parties.location,
        "status": "open",
        "hold_stock": false,
        "awaiting_stock": false,
        "amount_paid": 0,
    });
    let layby = json!({
        "layby_number": format!("{prefix}-LAY"),
        "customer_id": parties.customer,
        "location_id": parties.location,
        "due_date": day(0),
        "hold_stock": false,
        "status": "open",
        "amount_paid": 0,
        "created_by_user_id": owner,
    });
    let stock_return = json!({
        "team_id": team_id,
        "return_number": format!("{prefix}-RET"),
        "invoice_id": parties.invoice,
        "location_id": parties.location,
        "reason": "damaged",
        "disposition": "restock",
        "status": "draft",
        "created_by_user_id": owner,
    });
    let credit_note = json!({
        "credit_note_number": format!("{prefix}-CN"),
        "invoice_id": parties.invoice,
        "issue_date": day(0),
    });
    let purchase_order = json!({
        "team_id": team_id,
        "po_number": format!("{prefix}-PO"),
        "supplier_id": parties.supplier,
    });
    vec![
        (
            "sales-orders",
            "sales_orders",
            merged(money.clone(), &order),
        ),
        ("laybys", "laybys", merged(money.clone(), &layby)),
        ("returns", "stock_returns", stock_return),
        ("credit-notes", "credit_notes", merged(money, &credit_note)),
        ("purchase-orders", "purchase_orders", purchase_order),
    ]
}

#[actix_web::test]
async fn test_another_business_rows_stay_out_of_the_reports() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let other = app.add_team("reports-other-org");
    let theirs = |table: &str, row: Value| {
        add_rows(&app, table, vec![merged(json!({"team_id": other}), &row)]).remove(0)
    };
    let supplier = theirs("suppliers", json!({"name": "Foreign report supplier"}));
    let sku = theirs(
        "skus",
        json!({"our_ref": "FRN-1", "our_barcode": "FRN-1", "name": "Foreign", "design": "d",
               "fabric": "f"}),
    );
    let location = theirs(
        "locations",
        json!({"name": "Foreign store", "type": "warehouse"}),
    );
    let customer = theirs("customers", json!({"name": "Foreign customer"}));
    let bin = theirs(
        "location_bins",
        json!({"location_id": location, "code": "F1", "row_code": "F", "bay": 1, "level": 1}),
    );
    let invoice = theirs(
        "tax_invoices",
        json!({"invoice_number": "FRN-INV", "customer_id": customer, "issue_date": day(0),
               "subtotal_ex_vat": 1, "vat_amount": 0, "total_inc_vat": 1, "vat_rate": 0,
               "is_archive": true}),
    );
    let bill = theirs(
        "bills",
        json!({"bill_number": "FRN-BILL", "supplier_ref": "", "supplier_id": supplier,
               "issue_date": day(0), "currency": "ZAR", "fx_to_zar": 1, "amount_foreign": 1,
               "amount_zar": 1, "is_archive": true}),
    );
    let mut foreign = vec![
        (
            "stock-by-bin",
            theirs(
                "bin_stock",
                json!({"sku_id": sku, "bin_id": bin, "on_hand": 1}),
            ),
        ),
        (
            "supplier-prices",
            theirs(
                "sku_supplier_prices",
                json!({"sku_id": sku, "supplier_id": supplier, "latest_price": 1}),
            ),
        ),
        (
            "sales-history",
            theirs(
                "invoice_lines",
                json!({"invoice_id": invoice, "description": "Foreign sale", "qty": 1,
                       "unit_ex_vat": 1, "ex_vat": 1, "vat_amount": 0, "inc_vat": 1}),
            ),
        ),
        (
            "purchase-history",
            theirs(
                "bill_lines",
                json!({"bill_id": bill, "description": "Foreign purchase", "qty": 1,
                       "unit_amount": 1, "amount_foreign": 1}),
            ),
        ),
        (
            "audit-events",
            theirs(
                "books_events",
                json!({"document_type": "journal", "document_id": Uuid::new_v4(),
                       "action": "created"}),
            ),
        ),
        (
            "journals",
            theirs(
                "journal_entries",
                json!({"document_type": "manual", "document_id": Uuid::new_v4()}),
            ),
        ),
    ];
    let parties = Parties {
        customer,
        location,
        supplier,
        invoice,
    };
    for (resource, table, row) in documents(&app, other, "FRN", &parties) {
        // Our owner made them, who is not a member there.
        let id = add_unchecked_rows(&app, table, vec![row]).remove(0);
        foreign.push((resource, id));
    }
    for (resource, id) in foreign {
        let listed = workspace_rows(&owner, resource, &Value::Null).await;
        assert!(!ids(&listed).contains(&id.as_str()), "{resource}");
        // Python leaves GET /journals out, which leans on row-level security. It is on here.
        let listed = endpoint_rows(&owner, resource).await;
        assert!(!ids(&listed).contains(&id.as_str()), "{resource}");
    }
    // Ours, but pointing at the other business's rows: nothing of theirs may be joined in
    // (their names would be searchable and sortable).
    for (resource, table, row) in documents(&app, app.team_id(), "OWN", &parties) {
        add_unchecked_rows(&app, table, vec![row]);
        let joined = [
            "customer_name",
            "location_name",
            "supplier_name",
            "invoice_number",
        ];
        let known = definition(resource).fields.iter();
        let joined: Vec<&str> = known
            .map(|(field, _)| *field)
            .filter(|field| joined.contains(field))
            .collect();
        assert!(!joined.is_empty(), "{resource}");
        // Past the only page: the count needs the index alone, not the whole document.
        let count = async |q: &str, filters: Value| {
            let body = json!({"q": q, "filters": filters, "offset": 100});
            query(&owner, resource, body).await["total"].clone()
        };
        for field in joined {
            let empty = json!([{"field": field, "operator": "empty"}]);
            assert_eq!(count("OWN-", empty).await, 1, "{resource} {field}");
        }
        for name in [
            "Foreign customer",
            "Foreign store",
            "Foreign report supplier",
            "FRN-INV",
        ] {
            assert_eq!(count(name, json!([])).await, 0, "{resource} {name}");
        }
    }
}

/// Two bills on one day with several lines each, and one store's bins: every row ties on the
/// page's sort, so the endpoint's SQL order must decide, in both directions. The ids run
/// against that order, so a tie broken by id would reverse it.
#[actix_web::test]
async fn test_report_rows_that_tie_keep_their_endpoint_order() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let descending = |k: usize| format!("{:x}{k:031x}", 15 - k);
    let uuid = |k: usize| Uuid::parse_str(&descending(k)).unwrap();
    let supplier = insert(&app, "suppliers", json!({"name": "Tie supplier"}));
    let location = json!({"name": "Tie store", "type": "warehouse"});
    let location = insert(&app, "locations", location);
    let skus = (0..3).map(|i| {
        json!({"our_ref": format!("TIE-{i}"), "our_barcode": format!("TIE-{i}"),
               "name": format!("Tie {i}"), "design": format!("d{i}"), "fabric": "f"})
    });
    let skus = add_rows(&app, "skus", skus.collect());
    let bills = ["A", "B"].map(|letter| {
        json!({"bill_number": format!("TIE-BILL-{letter}"), "supplier_ref": "",
               "supplier_id": supplier, "issue_date": "2026-03-01", "currency": "ZAR",
               "fx_to_zar": 1, "amount_foreign": 1, "amount_zar": 1, "is_archive": true})
    });
    let bills = add_rows(&app, "bills", bills.to_vec());
    let bins = [1, 2].map(|bay| {
        json!({"location_id": location, "code": format!("T{bay}"), "row_code": "T", "bay": bay,
               "level": 1})
    });
    let bins = add_rows(&app, "location_bins", bins.to_vec());
    let lines = (0..6).map(|k| {
        json!({"id": uuid(k), "bill_id": bills[k / 3], "description": format!("Tie line {}", k % 3),
               "qty": 1, "unit_amount": 1, "amount_foreign": 1, "sort_order": k % 3})
    });
    add_rows(&app, "bill_lines", lines.collect());
    let stock = (0..6).map(
        |k| json!({"id": uuid(6 + k), "sku_id": skus[k % 3], "bin_id": bins[k / 3], "on_hand": 1}),
    );
    add_rows(&app, "bin_stock", stock.collect());
    for (resource, field) in [
        ("purchase-history", "issue_date"),
        ("stock-by-bin", "location_name"),
    ] {
        let listed = endpoint_rows(&owner, resource).await;
        let listed = ids(&listed);
        assert_eq!(listed.len(), 6, "{resource}");
        assert!(!listed.is_sorted(), "{resource}");
        for direction in ["desc", "asc"] {
            let sort = json!({"field": field, "direction": direction});
            let sorted = workspace_rows(&owner, resource, &sort).await;
            assert_eq!(ids(&sorted), listed, "{resource} {direction}");
        }
        // Without a sort, the endpoint's order is the order.
        let unsorted = workspace_rows(&owner, resource, &Value::Null).await;
        assert_eq!(ids(&unsorted), listed, "{resource}");
    }
}

/// A piece of a UUID in an `id` or `*_id` column is no match; ids stay filterable.
#[actix_web::test]
async fn test_search_does_not_read_hidden_ids() {
    let (_app, viewers) = reports().await;
    let owner = &viewers.owner;
    let mut probed = 0;
    for known in DEFINITIONS {
        let Definition {
            resource, fields, ..
        } = known;
        let is_hidden =
            |(field, kind): &&(&str, Kind)| kind.is_text() && !known.is_searched(field, *kind);
        let searched = fields
            .iter()
            .filter(|(field, kind)| known.is_searched(field, *kind));
        let searched: Vec<&str> = searched.map(|(field, _)| *field).collect();
        let body = json!({"lifecycle": "all", "limit": 100});
        let page = query(owner, resource, body).await;
        let rows = page["items"].as_array().unwrap();
        for (field, _) in fields.iter().filter(is_hidden) {
            let mut known_values = rows.iter().filter_map(|row| row[*field].as_str());
            let Some(value) = known_values.next() else {
                continue;
            };
            probed += 1;
            let fragment = &value[9..23];
            let body = json!({"lifecycle": "all", "q": fragment, "limit": 100});
            let page = query(owner, resource, body).await;
            // Only a shown column may match (an audit link carries its record's id).
            for row in page["items"].as_array().unwrap() {
                let shown = searched
                    .iter()
                    .any(|field| casefold(&row[*field].to_string()).contains(fragment));
                assert!(shown, "{resource} {field}");
            }
            if *resource != "audit-events" {
                assert_eq!(page["total"], 0, "{resource} {field}");
            }
            let filters = json!([{"field": field, "operator": "eq", "value": value}]);
            let body = json!({"lifecycle": "all", "filters": filters});
            let filtered = query(owner, resource, body).await;
            assert!(
                filtered["total"].as_i64().unwrap() > 0,
                "{resource} {field}"
            );
        }
    }
    assert!(probed >= 20, "{probed}");
}
