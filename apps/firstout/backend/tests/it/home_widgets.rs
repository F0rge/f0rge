//! Home widgets: each figure equals the page it summarises, for the right people only.
//!
//! Python fills the tables through its models; `rows::insert` does the same here.
//! `test_split_cents_sums_exactly_and_favours_the_largest_remainders` is a unit test.

use std::collections::BTreeMap;

use actix_web::http::Method;
use chrono::{DateTime, Datelike, Days, NaiveDate, TimeDelta, Utc};
use futures_util::future::join_all;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, OWNER_EMAIL, TestApp,
    factories::{
        customers::create_customer,
        ledger::list,
        parties::create_zar_supplier,
        rows::{insert, owner_id},
        storefront::shop,
        values::{day, dec, decimal, text, today},
    },
    row,
};

const HOME: &str = "/api/v1/home";
const LAYOUT: &str = "/api/v1/home/layout";
const STOCK_REQUESTS: &str = "/api/v1/ops-commerce/v1/stock-requests";
const WIDGETS: [&str; 9] = [
    "needs-ordering",
    "running-low",
    "best-sellers",
    "orders-in-progress",
    "arriving",
    "stock-age",
    "owed",
    "bills-to-pay",
    "cash",
];

#[actix_web::test]
async fn fx_core_6_layout_rejects_an_oversized_list_before_checking_widgets() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let widgets = vec![json!({"key": "x", "size": "m"}); 13];
    let response = owner.put(LAYOUT, json!({"widgets": widgets})).await;
    assert_eq!(
        response.expect(422),
        json!({"detail": [{
            "type": "too_long",
            "loc": ["body", "widgets"],
            "msg": "List should have at most 12 items after validation, not 13",
            "input": widgets,
            "ctx": {"field_type": "List", "max_length": 12, "actual_length": 13}
        }]})
    );
    assert_eq!(owner.get(LAYOUT).await.expect(200)["widgets"], Value::Null);
}

async fn widget(client: &Client, name: &str, query: &[(&str, &str)]) -> Value {
    let request = client.request(Method::GET, &format!("{HOME}/{name}"));
    request.query(query).send().await.expect(200)
}

async fn status(client: &Client, name: &str, query: &[(&str, &str)]) -> u16 {
    let request = client.request(Method::GET, &format!("{HOME}/{name}"));
    request.query(query).send().await.status()
}

/// One field of every row of a list.
#[track_caller]
fn each<'a>(rows: &'a Value, field: &str) -> Vec<&'a Value> {
    list(rows).iter().map(|row| &row[field]).collect()
}

/// This long ago, for a timestamp column.
fn ago(days: i64) -> DateTime<Utc> {
    Utc::now() - TimeDelta::days(days)
}

/// Python's `_sku`: a product at R100 whose names all follow from the code, with more
/// columns set. Returns the ID.
fn product(app: &TestApp, our_ref: &str, columns: Value) -> String {
    let mut row = json!({
        "our_ref": our_ref,
        "our_barcode": our_ref,
        "name": our_ref,
        "design": our_ref,
        "fabric": "-",
        "retail_ex_vat": "100",
    });
    let Value::Object(columns) = columns else {
        panic!("columns: {columns}");
    };
    row.as_object_mut().unwrap().extend(columns);
    insert(app, "skus", row)
}

/// Python's `_shelf`.
fn shelf(app: &TestApp, sku_id: &str, location_id: &str, quantity: i64, cost: &str) {
    insert(
        app,
        "location_stock",
        json!({"sku_id": sku_id, "location_id": location_id, "on_hand": quantity, "unit_cost_zar": cost}),
    );
}

/// Production refuses a negative balance; Python's test tables do not.
fn allow_oversold(app: &TestApp) {
    app.sql(
        "ALTER TABLE location_stock DROP CONSTRAINT ck_location_stock_on_hand",
        &[],
    );
}

fn component(app: &TestApp, kit: &str, part: &str, quantity: i64) {
    insert(
        app,
        "sku_bom_lines",
        json!({"parent_sku_id": kit, "component_sku_id": part, "qty": quantity}),
    );
}

/// A line of a sales order: product, quantity, held quantity, unit price without VAT.
type OrderLine<'a> = (&'a str, i64, i64, &'a str);

/// Python's `_order`: a sales order that awaits stock, unless `columns` say otherwise.
/// Returns the ID.
fn order(
    app: &TestApp,
    customer_id: &str,
    number: &str,
    lines: &[OrderLine<'_>],
    paid: &str,
    columns: Value,
) -> String {
    let subtotal: Decimal = lines
        .iter()
        .map(|(_, quantity, _, unit)| dec(unit) * Decimal::from(*quantity))
        .sum();
    let mut row = json!({
        "so_number": number,
        "customer_id": customer_id,
        "hold_stock": false,
        "awaiting_stock": false,
        "status": "awaiting_stock",
        "subtotal_ex_vat": subtotal,
        "vat_amount": subtotal * dec("0.15"),
        "total_inc_vat": subtotal * dec("1.15"),
        "vat_rate": "0.15",
        "amount_paid": paid,
    });
    let Value::Object(columns) = columns else {
        panic!("columns: {columns}");
    };
    let team_id = columns.get("team_id").cloned();
    row.as_object_mut().unwrap().extend(columns);
    let id = insert(app, "sales_orders", row);
    for (sku_id, quantity, held, unit) in lines {
        let name = app.value(
            "SELECT to_jsonb(name) AS value FROM skus WHERE id = $1::uuid",
            &[sku_id],
        );
        insert(
            app,
            "sales_order_lines",
            json!({
                "team_id": team_id.clone().unwrap_or_else(|| json!(app.team_id())),
                "sales_order_id": id,
                "sku_id": sku_id,
                "qty": quantity,
                "held_qty": held,
                "unit_ex_vat": unit,
                "description": name,
            }),
        );
    }
    id
}

/// Python's `_layby`: one unit at R1000.
fn layby(
    app: &TestApp,
    (customer_id, location_id): (&str, &str),
    number: &str,
    sku_id: &str,
    paid: &str,
    (status, hold_stock): (&str, bool),
) {
    let id = insert(
        app,
        "laybys",
        json!({
            "layby_number": number,
            "customer_id": customer_id,
            "location_id": location_id,
            "due_date": "2027-01-31",
            "hold_stock": hold_stock,
            "status": status,
            "subtotal_ex_vat": "1000",
            "vat_amount": "150",
            "total_inc_vat": "1150",
            "vat_rate": "0.15",
            "amount_paid": paid,
            "created_by_user_id": owner_id(app),
        }),
    );
    insert(
        app,
        "layby_lines",
        json!({"layby_id": id, "sku_id": sku_id, "qty": 1, "unit_ex_vat": "1000"}),
    );
}

/// Python's `_invoice`: issues products at their own price. A line is (product, quantity).
async fn invoice(client: &Client, customer_id: &str, issue_date: &str, lines: &[(&str, i64)]) {
    let lines: Vec<Value> = lines
        .iter()
        .map(|(sku_id, quantity)| json!({"description": "Item", "qty": quantity, "sku_id": sku_id}))
        .collect();
    let body = json!({"customer_id": customer_id, "issue_date": issue_date, "lines": lines});
    client.post("/api/v1/invoices", body).await.expect(201);
}

/// Python's `_request`: shoppers waiting for a product since this many days.
fn waiting(sku_id: &str, shoppers: i64, days: i64) -> Value {
    json!({"source_sku_id": sku_id, "waiting": shoppers, "oldest_at": ago(days)})
}

#[actix_web::test]
async fn test_empty_business() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    assert_eq!(
        widget(&owner, "needs-ordering", &[]).await,
        json!({"items": [], "shoppers_as_of": null})
    );
    for name in ["running-low", "best-sellers"] {
        assert_eq!(widget(&owner, name, &[]).await, json!({"items": []}));
    }
    let orders = widget(&owner, "orders-in-progress", &[]).await;
    assert_eq!(each(&orders["stages"], "count"), [0, 0, 0, 0]);
    assert_eq!(orders["items"], json!([]));
    let arriving = widget(&owner, "arriving", &[]).await;
    for units in ["late_units", "later_units", "unknown_units"] {
        assert_eq!(arriving[units], 0.0, "{units}");
    }
    assert_eq!(each(&arriving["weeks"], "units"), [0.0; 8]);
    let age = widget(&owner, "stock-age", &[]).await;
    assert_eq!(age["items"], json!([]));
    let owed = widget(&owner, "owed", &[]).await;
    assert_eq!(each(&owed["buckets"], "zar"), ["0.00"; 4]);
    assert_eq!(owed["items"], json!([]));
    let bills = widget(&owner, "bills-to-pay", &[]).await;
    assert_eq!(bills["overdue_zar"], "0.00");
    assert_eq!(bills["later_zar"], "0.00");
    assert_eq!(bills["items"], json!([]));
    let cash = widget(&owner, "cash", &[]).await;
    let weeks = list(&cash["weeks"]);
    assert_eq!(weeks.len(), 12);
    assert!(text(&weeks[11]["week_start"]) <= day(0).as_str());
    for week in weeks {
        assert_eq!(week["in_zar"], "0.00");
        assert_eq!(week["out_zar"], "0.00");
    }
}

#[actix_web::test]
async fn test_each_role_sees_only_its_widgets() {
    for (role, sales, books, costs) in [
        ("warehouse", false, false, false),
        ("till", false, false, false),
        ("buyer", true, false, true),
        ("books", true, true, true),
    ] {
        let app = TestApp::new().await;
        for name in WIDGETS.iter().chain(&["layout"]) {
            assert_eq!(status(&app.anonymous(), name, &[]).await, 401, "{name}");
        }
        let person = app.staff(&format!("home-{role}@example.com"), role).await;
        for name in WIDGETS {
            let allowed = match name {
                "best-sellers" => sales,
                "owed" | "bills-to-pay" | "cash" => books,
                _ => true,
            };
            let expected = if allowed { 200 } else { 403 };
            assert_eq!(status(&person, name, &[]).await, expected, "{role}: {name}");
        }
        let sku_id = product(&app, &format!("AGE-{role}"), json!({}));
        let kramerville = app.location_id(&person, "Kramerville").await;
        shelf(&app, &sku_id, &kramerville, 2, "40.00");
        let age = widget(&person, "stock-age", &[]).await;
        let cost = age["items"][0].get("cost_zar").unwrap();
        assert_eq!(!cost.is_null(), costs, "{role}");
    }
}

#[actix_web::test]
async fn test_needs_ordering() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let shop = shop(&app, false).await;
    allow_oversold(&app);
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let warehouse = app.location_id(&owner, "Kramerville").await;
    let customer = create_customer(&owner, "Layby Customer").await;
    let named = |our_ref: &str, name: &str| product(&app, our_ref, json!({"name": name}));

    let sofa = named("NO-SOFA", "Sofa");
    shelf(&app, &sofa, &showroom, 2, "40.00");
    // An oversold branch does not cancel the showroom.
    shelf(&app, &sofa, &warehouse, -5, "40.00");
    let reservation = Uuid::new_v4().to_string();
    app.sql(
        "INSERT INTO stock_reservations (id, sku_id, qty, holder_kind, holder_id, location_id)
         VALUES (gen_random_uuid(), $1::uuid, 1, 'basket', $2::uuid, $3::uuid)",
        &[&sofa, &reservation, &showroom],
    );
    insert(&app, "sku_stock", json!({"sku_id": sofa, "on_order": 1}));
    let lamp = named("NO-LAMP", "Lamp");
    shelf(&app, &lamp, &showroom, 5, "40.00");
    let held = named("NO-HELD", "Held");
    let open = |number: &str, lines: &[OrderLine<'_>], paid: &str, columns: Value| {
        order(&app, &customer, number, lines, paid, columns)
    };
    let first = open(
        "SO-H1",
        &[
            (&sofa, 3, 0, "300"),
            (&lamp, 1, 0, "100"),
            (&held, 1, 1, "400"),
        ],
        "1000.01",
        json!({"created_at": ago(9)}),
    );

    let kit = named("NO-KIT", "Dining set");
    let table = named("NO-TABLE", "Table");
    let chair = named("NO-CHAIR", "Chair");
    component(&app, &kit, &table, 1);
    component(&app, &kit, &chair, 4);
    let place = (customer.as_str(), showroom.as_str());
    layby(&app, place, "LB-H1", &kit, "500.00", ("ready", false));
    layby(&app, place, "LB-H2", &lamp, "50.00", ("open", true));
    let gone = json!({"name": "Archived", "is_archived": true});
    let gone = product(&app, "NO-GONE", gone);
    open("SO-H2", &[(&gone, 1, 0, "10")], "0", json!({}));
    let invoiced = json!({"status": "invoiced"});
    open("SO-H3", &[(&sofa, 9, 0, "10")], "0", invoiced);

    let pair = named("NO-PAIR", "Pair");
    let twice = [(pair.as_str(), 1, 0, "10"), (pair.as_str(), 1, 0, "10")];
    open("SO-H4", &twice, "0", json!({}));
    let wanted = named("NO-WANTED", "Wanted");
    let back = named("NO-BACK", "Back in stock");
    shelf(&app, &back, &warehouse, 1, "40.00");
    let taken = named("NO-TAKEN", "Last one sold");
    shelf(&app, &taken, &showroom, 1, "40.00");
    open("SO-H5", &[(&taken, 1, 0, "10")], "0", json!({}));

    let data = widget(&owner, "needs-ordering", &[]).await;
    assert_eq!(data.get("shoppers_as_of"), Some(&Value::Null));
    assert_eq!(
        each(&data["items"], "our_ref"),
        ["NO-CHAIR", "NO-PAIR", "NO-SOFA", "NO-TABLE"]
    );

    let report = json!([
        waiting(&wanted, 3, 20),
        waiting(&back, 1, 5),
        waiting(&taken, 2, 5),
        waiting(&Uuid::new_v4().to_string(), 9, 5),
    ]);
    let response = shop.put(STOCK_REQUESTS, json!({"items": report})).await;
    assert_eq!(response.expect(200), json!({"products": 4}));

    let data = widget(&owner, "needs-ordering", &[]).await;
    assert!(data["shoppers_as_of"].is_string());
    let items = &data["items"];
    assert_eq!(
        each(items, "our_ref"),
        [
            "NO-CHAIR",
            "NO-PAIR",
            "NO-SOFA",
            "NO-TABLE",
            "NO-TAKEN",
            "NO-WANTED"
        ]
    );
    let item = |our_ref: &str| row(items, "our_ref", our_ref);
    // The last one on the shelf goes to an order, so the shoppers still need one bought.
    let last = item("NO-TAKEN");
    assert_eq!(last["covered_qty"], 1.0);
    assert_eq!(last["to_order_qty"], 1.0);
    assert_eq!(last["shoppers_waiting"], 2);
    // One product on two lines of one order is one document of two.
    assert_eq!(each(&item("NO-PAIR")["documents"], "qty"), [2.0]);

    // 2 on the showroom shelf less 1 in a till basket, plus 1 on order, cover 2 of the 3 sold.
    let sofa_row = item("NO-SOFA");
    assert_eq!(sofa_row["on_hand"], 1.0);
    assert_eq!(sofa_row["on_order"], 1.0);
    assert_eq!(sofa_row["sold_qty"], 3.0);
    assert_eq!(sofa_row["covered_qty"], 2.0);
    assert_eq!(sofa_row["to_order_qty"], 1.0);
    // The order's payment splits over all three lines by value incl. VAT: 1035/115/460 of 1000.01.
    assert_eq!(sofa_row["deposits_zar"], "642.86");
    assert_eq!(
        sofa_row["documents"],
        json!([{
            "id": first,
            "kind": "sales_order",
            "number": "SO-H1",
            "customer_name": "Layby Customer",
            "qty": 3.0,
            "amount_paid": "1000.01",
            "total_inc_vat": "1610.00",
            "days_waiting": 9,
        }])
    );
    // A ready layby still takes its kit from the shelf: four chairs and a table, never the kit.
    let (chairs, tables) = (item("NO-CHAIR"), item("NO-TABLE"));
    assert_eq!(chairs["to_order_qty"], 4.0);
    assert_eq!(tables["to_order_qty"], 1.0);
    assert_eq!(
        decimal(&chairs["deposits_zar"]) + decimal(&tables["deposits_zar"]),
        dec("500")
    );
    assert_eq!(chairs["documents"][0]["kind"], "layby");
    let shopper = item("NO-WANTED");
    assert_eq!(shopper["sold_qty"], 0.0);
    assert_eq!(shopper["to_order_qty"], 1.0);
    assert_eq!(shopper["shoppers_waiting"], 3);
    assert_eq!(shopper["oldest_wait_days"], 20);
    assert_eq!(shopper["deposits_zar"], "0.00");

    // A new report replaces the old one; duplicates and bad counts are refused.
    let empty = json!({"items": []});
    shop.put(STOCK_REQUESTS, empty.clone()).await.expect(200);
    let data = widget(&owner, "needs-ordering", &[]).await;
    assert!(!each(&data["items"], "our_ref").contains(&&json!("NO-WANTED")));
    let since = |oldest_at: &str| {
        let mut request = waiting(&wanted, 1, 5);
        request["oldest_at"] = json!(oldest_at);
        json!([request])
    };
    // A count no JSON library here can hold: the text is put in below.
    let mut endless = waiting(&wanted, 1, 5);
    endless["waiting"] = json!("ENDLESS");
    for bad in [
        json!([waiting(&wanted, 1, 5), waiting(&wanted, 1, 5)]),
        json!([waiting(&wanted, 0, 5)]),
        json!([endless]),
        // Dates Home could not turn into a shop day, or that lie ahead.
        since("9999-12-31T23:00:00Z"),
        since("9999-12-31T23:00:00-05:00"),
        since("0001-01-01T00:00:00+05:00"),
        json!([waiting(&wanted, 1, -2)]),
    ] {
        let body = json!({"items": bad}).to_string();
        let body = body.replace("\"ENDLESS\"", &format!("1{}", "0".repeat(30)));
        let request = shop.request(Method::PUT, STOCK_REQUESTS);
        let response = request.bytes("application/json", body.clone()).send().await;
        assert_eq!(response.status(), 422, "{body}: {}", response.text());
    }
    // A colleague's session is not the shop's token.
    let colleague = shop
        .without_header("X-Ops-Company-ID")
        .with_bearer(&app.token_for(OWNER_EMAIL).sign());
    let refused = colleague.put(STOCK_REQUESTS, empty).await;
    assert_eq!(refused.status(), 401, "{}", refused.text());
}

#[actix_web::test]
async fn test_concurrent_shop_reports_replace_one_row() {
    let app = TestApp::new().await;
    let shop = shop(&app, false).await;
    let reports = (1..=4).map(|shoppers| {
        let items = json!([waiting(&Uuid::new_v4().to_string(), shoppers, 0)]);
        shop.put(STOCK_REQUESTS, json!({"items": items}))
    });
    // The client sends when polled: `join_all` starts all four before one answers.
    let reports: Vec<_> = reports.collect();
    for report in join_all(reports).await {
        report.expect(200);
    }
    let rows = app.rows("SELECT id FROM storefront_stock_request_reports", &[]);
    assert_eq!(rows.len(), 1);
}

#[actix_web::test]
async fn test_running_low() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let customer = create_customer(&owner, "Layby Customer").await;
    let fast = product(&app, "RL-FAST", json!({"lead_time_days": 21}));
    let zero = product(&app, "RL-ZERO", json!({}));
    let plenty = product(&app, "RL-PLENTY", json!({}));
    let stopped = product(&app, "RL-STOP", json!({"do_not_reorder": true}));
    let old = product(&app, "RL-OLD", json!({}));
    let kit = product(&app, "RL-KIT", json!({}));
    let part = product(&app, "RL-PART", json!({}));
    component(&app, &kit, &part, 1);
    for (sku_id, quantity) in [
        (&fast, 1),
        (&plenty, 9),
        (&stopped, 1),
        (&old, 0),
        (&part, 5),
    ] {
        shelf(&app, sku_id, &showroom, quantity, "40.00");
    }
    let sold_today = [(&*fast, 2), (&*zero, 1), (&*plenty, 1), (&*stopped, 1)];
    invoice(&owner, &customer, &day(0), &sold_today).await;
    invoice(&owner, &customer, &day(-10), &[(&fast, 1), (&kit, 1)]).await;
    invoice(&owner, &customer, &day(-61), &[(&old, 5)]).await;

    let data = widget(&owner, "running-low", &[]).await;
    let items = &data["items"];
    assert_eq!(each(items, "our_ref"), ["RL-ZERO", "RL-FAST"]);
    assert_eq!(each(items, "days_left"), [0, 20]);
    assert_eq!(items[1]["sold_qty"], 3.0);
    assert_eq!(each(items, "lead_time_days"), [30, 21]);
    assert_eq!(each(items, "lead_time_is_default"), [true, false]);
    let rule = [
        ("days", "90"),
        ("max_on_hand", "9"),
        ("include_do_not_reorder", "true"),
    ];
    let wide = widget(&owner, "running-low", &rule).await;
    assert_eq!(
        each(&wide["items"], "our_ref"),
        [
            "RL-OLD",
            "RL-ZERO",
            "RL-FAST",
            "RL-STOP",
            "RL-PART",
            "RL-PLENTY"
        ]
    );
    // The same invoiced quantities as the Sales by SKU report over the same days.
    let report = owner.request(Method::GET, "/api/v1/reports/sales-by-sku");
    let report = report.query(&[("from", &day(-89)), ("to", &day(0))]);
    let report = report.send().await.expect(200);
    for item in list(&wide["items"]) {
        // The report keeps kits whole.
        let sku_id = if item["sku_id"] == part {
            &kit
        } else {
            text(&item["sku_id"])
        };
        let sold = row(&report["lines"], "sku_id", sku_id);
        assert_eq!(sold["qty"].as_f64(), item["sold_qty"].as_f64(), "{item}");
    }
    for bad in [
        ("days", "45"),
        ("max_on_hand", "-1"),
        ("max_on_hand", "100"),
    ] {
        assert_eq!(status(&owner, "running-low", &[bad]).await, 422, "{bad:?}");
    }
}

#[actix_web::test]
async fn test_running_low_counts_a_sold_kit_as_its_components() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let customer = create_customer(&owner, "Layby Customer").await;
    let kit = product(&app, "RK-SET", json!({"do_not_reorder": true}));
    let chair = product(&app, "RK-CHAIR", json!({}));
    component(&app, &kit, &chair, 4);
    shelf(&app, &chair, &showroom, 2, "40.00");
    invoice(&owner, &customer, &day(0), &[(&kit, 2), (&chair, 1)]).await;

    let all = [("include_do_not_reorder", "true")];
    let data = widget(&owner, "running-low", &all).await;
    // Two sets of four and one on its own; 2 left at 9 in 60 days.
    assert_eq!(each(&data["items"], "our_ref"), ["RK-CHAIR"]);
    assert_eq!(each(&data["items"], "sold_qty"), [9.0]);
    assert_eq!(each(&data["items"], "days_left"), [13]);
}

#[actix_web::test]
async fn test_arriving_by_expected_week() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_zar_supplier(&owner, "Arriving Maker").await;
    let weekday = i64::from(today().weekday().num_days_from_monday());
    let lead = |our_ref: &str, days: i64| product(&app, our_ref, json!({"lead_time_days": days}));
    // Ordered 10 days ago, so the lead time alone decides when each product is expected.
    let late = lead("AR-LATE", 3);
    let now = lead("AR-NOW", 10);
    let third = lead("AR-THIRD", 10 + 14 - weekday);
    let later = lead("AR-LATER", 100);
    let unknown = product(&app, "AR-UNKNOWN", json!({}));

    let order = |number: &str, status: &str, is_archive: bool, lines: &[(&str, i64)]| {
        let id = insert(
            &app,
            "purchase_orders",
            json!({
                "po_number": number,
                "supplier_id": supplier,
                "status": status,
                "ordered_at": ago(10),
                "is_archive": is_archive,
            }),
        );
        for (sku_id, quantity) in lines {
            let line = json!({"po_id": id, "sku_id": sku_id, "qty": quantity});
            insert(&app, "po_lines", line);
        }
    };
    order("PO-A1", "on_water", false, &[(&late, 2), (&now, 3)]);
    let open = [(&*third, 4), (&*later, 5), (&*unknown, 6)];
    order("PO-A2", "open", false, &open);
    order("PO-A3", "on_water", false, &[(&late, 7)]);
    order("PO-A4", "received", false, &[(&now, 50)]);
    order("PO-A5", "on_water", true, &[(&now, 50)]);

    let data = widget(&owner, "arriving", &[]).await;
    assert_eq!(data["late_units"], 9.0);
    assert_eq!(data["later_units"], 5.0);
    assert_eq!(data["unknown_units"], 6.0);
    assert_eq!(
        each(&data["weeks"], "units"),
        [3.0, 0.0, 4.0, 0.0, 0.0, 0.0, 0.0, 0.0]
    );
    assert_eq!(data["weeks"][0]["week_start"], day(-weekday));
    // An order is expected when its last product is, and late only once that day has passed.
    let expected = [
        ("PO-A3", 7.0, day(-7), 7),
        ("PO-A1", 5.0, day(0), 0),
        ("PO-A2", 15.0, day(90), 0),
    ];
    let items = list(&data["items"]);
    assert_eq!(items.len(), expected.len());
    for (item, (number, units, expected_on, late_days)) in items.iter().zip(expected) {
        assert_eq!(item["po_number"], number);
        assert_eq!(item["units"], units, "{number}");
        assert_eq!(item["expected_on"], expected_on, "{number}");
        assert_eq!(item["late_days"], late_days, "{number}");
    }
}

#[actix_web::test]
async fn test_best_sellers_share_home_performance_documents() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = create_customer(&owner, "Layby Customer").await;
    let chair = product(&app, "BS-CHAIR", json!({}));
    let stool = product(&app, "BS-STOOL", json!({}));
    invoice(&owner, &customer, &day(-1), &[(&chair, 2), (&stool, 1)]).await;
    invoice(&owner, &customer, &day(-8), &[(&chair, 1)]).await;
    // Today is not complete.
    invoice(&owner, &customer, &day(0), &[(&stool, 9)]).await;
    let week = [("days", "7")];
    let data = widget(&owner, "best-sellers", &week).await;
    let items = &data["items"];
    assert_eq!(each(items, "our_ref"), ["BS-CHAIR", "BS-STOOL"]);
    assert_eq!(each(items, "qty"), [2.0, 1.0]);
    assert_eq!(each(items, "net_zar"), ["200.00", "100.00"]);
    assert_eq!(each(items, "previous_net_zar"), ["100.00", "0.00"]);
    let performance = widget(&owner, "performance", &week).await;
    assert_eq!(performance["current"]["totals"]["net_sales_zar"], "300.00");
    assert_eq!(status(&owner, "best-sellers", &[("days", "14")]).await, 422);
}

#[actix_web::test]
async fn test_locations_of_another_business_or_archived_are_not_found() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let team_id = app.add_team("elsewhere-home");
    let foreign = json!({"team_id": team_id, "name": "Elsewhere", "type": "showroom"});
    let foreign = insert(&app, "locations", foreign);
    let archived = json!({"name": "Closed", "type": "showroom", "is_archived": true});
    let archived = insert(&app, "locations", archived);
    for location in [foreign, archived, Uuid::new_v4().to_string()] {
        let query = [("location_id", location.as_str())];
        assert_eq!(status(&owner, "best-sellers", &query).await, 404);
    }
}

#[actix_web::test]
async fn test_orders_follow_delivery_states() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = create_customer(&owner, "Layby Customer").await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let sku_id = product(&app, "OIP", json!({}));
    for (number, state, delivery) in [
        ("SO-A", "awaiting_stock", None),
        ("SO-R", "open", None),
        ("SO-P", "open", Some("packed")),
        ("SO-L", "open", Some("loaded")),
        ("SO-D", "open", Some("delivered")),
        ("SO-C", "open", Some("cancelled")),
    ] {
        let lines = [(sku_id.as_str(), 1, 1, "100")];
        let columns = json!({"status": state});
        let order = order(&app, &customer, number, &lines, "0", columns);
        if let Some(delivery) = delivery {
            insert(
                &app,
                "deliveries",
                json!({
                    "source_type": "sales_order",
                    "sales_order_id": order,
                    "status": delivery,
                    "delivery_number": format!("DEL-{number}"),
                    "location_id": showroom,
                    "created_by_user_id": owner_id(&app),
                }),
            );
        }
    }
    let data = widget(&owner, "orders-in-progress", &[]).await;
    let stages: BTreeMap<&str, &Value> = list(&data["stages"])
        .iter()
        .map(|row| (text(&row["stage"]), &row["count"]))
        .collect();
    let expected = [
        ("awaiting_stock", &json!(1)),
        ("ready", &json!(2)),
        ("packed", &json!(1)),
        ("on_the_way", &json!(1)),
    ];
    assert_eq!(stages, expected.into());
    let items: BTreeMap<&str, &str> = list(&data["items"])
        .iter()
        .map(|row| (text(&row["number"]), text(&row["stage"])))
        .collect();
    let expected = [
        ("SO-A", "awaiting_stock"),
        ("SO-R", "ready"),
        ("SO-C", "ready"),
        ("SO-P", "packed"),
        ("SO-L", "on_the_way"),
    ];
    assert_eq!(items, expected.into());
}

#[track_caller]
fn total(rows: &[Value], field: &str) -> Decimal {
    rows.iter().map(|row| decimal(&row[field])).sum()
}

/// Owed equals the Invoices summary, Bills the Bills summary, Cash the Payments rule.
#[actix_web::test]
async fn test_money_widgets_equal_the_books_pages() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = create_customer(&owner, "Layby Customer").await;
    let sku_id = product(&app, "MONEY", json!({}));
    for age in [0, 20, 45, 90] {
        invoice(&owner, &customer, &day(-age), &[(&sku_id, 1)]).await;
    }
    let supplier = create_zar_supplier(&owner, "Home supplier").await;
    for (due_in, amount, approval) in [
        (-10, "100.00", "approved"),
        (3, "250.00", "approved"),
        (70, "40.00", "approved"),
        (10, "15.00", "awaiting_approval"),
        (10, "99.00", "draft"),
    ] {
        let bill = json!({
            "supplier_id": supplier,
            "supplier_ref": format!("REF-{due_in}-{approval}"),
            "issue_date": day(due_in - 30),
            "due_date": day(due_in),
            "currency": "ZAR",
            "approval_status": approval,
            "lines": [{"description": "Stock", "qty": 1, "unit_amount": amount}],
        });
        owner.post("/api/v1/bills", bill).await.expect(201);
    }

    let owed = widget(&owner, "owed", &[]).await;
    let buckets = list(&owed["buckets"]);
    let invoices = owner.get("/api/v1/invoices/summary").await.expect(200);
    assert_eq!(total(buckets, "zar"), decimal(&invoices["outstanding_zar"]));
    assert_eq!(
        total(&buckets[1..], "zar"),
        decimal(&invoices["overdue_zar"])
    );
    let count: i64 = buckets.iter().map(|b| b["count"].as_i64().unwrap()).sum();
    assert_eq!(invoices["outstanding_count"], count);

    let bills = widget(&owner, "bills-to-pay", &[]).await;
    let summary = owner.get("/api/v1/bills/summary").await.expect(200);
    let due = decimal(&bills["overdue_zar"])
        + decimal(&bills["later_zar"])
        + total(list(&bills["weeks"]), "zar");
    assert_eq!(
        decimal(&bills["overdue_zar"]),
        decimal(&summary["overdue_zar"])
    );
    assert_eq!(bills["overdue_count"], summary["overdue_count"]);
    assert_eq!(due, decimal(&summary["owing_zar"]));
    assert_eq!(summary["owing_count"], list(&bills["items"]).len());

    // `PaymentCRUD.summary`: payments that are not void, by day.
    let cash = widget(&owner, "cash", &[]).await;
    for week in list(&cash["weeks"]) {
        let start: NaiveDate = text(&week["week_start"]).parse().unwrap();
        let end = (start + Days::new(7)).min(today() + Days::new(1));
        for (field, direction) in [("in_zar", "in"), ("out_zar", "out")] {
            let paid = app.value(
                "SELECT to_jsonb(coalesce(sum(amount_zar), 0)::text) AS value FROM payments
                 WHERE voided_at IS NULL AND paid_on >= $1::date AND paid_on < $2::date AND direction = $3",
                &[&start.to_string(), &end.to_string(), direction],
            );
            assert_eq!(decimal(&week[field]), decimal(&paid), "{start} {field}");
        }
    }
}

#[actix_web::test]
async fn test_stock_age_costs_equal_the_stock_valuation_report() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    allow_oversold(&app);
    let showroom = app.location_id(&owner, "Bedfordview").await;
    for (our_ref, quantity, cost) in [
        ("SA-1", 3, "10.005"),
        ("SA-2", 1, "99.99"),
        ("SA-3", -2, "5.00"),
    ] {
        let sku_id = product(&app, our_ref, json!({"category": "Seating"}));
        shelf(&app, &sku_id, &showroom, quantity, cost);
    }
    let data = widget(&owner, "stock-age", &[]).await;
    let valuation = owner.get("/api/v1/reports/stock-valuation").await;
    let valuation = valuation.expect(200);
    let rows = list(&data["items"]);
    let costs = rows.iter().flat_map(|row| list(&row["cost_zar"]));
    assert_eq!(
        costs.map(decimal).sum::<Decimal>(),
        decimal(&valuation["total_value_zar"])
    );
    let units = rows.iter().flat_map(|row| list(&row["units"]));
    assert_eq!(
        Some(units.map(|units| units.as_f64().unwrap()).sum::<f64>()),
        valuation["total_on_hand"].as_f64()
    );
}

#[actix_web::test]
async fn test_stock_age_bands_by_last_receipt_else_creation() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let supplier = create_zar_supplier(&owner, "Age Maker").await;
    let made = |our_ref: &str, category: &str, days: i64| {
        let columns = json!({"category": category, "created_at": ago(days)});
        product(&app, our_ref, columns)
    };
    for (days, quantity) in [(60, 1), (61, 2), (120, 4), (121, 8), (180, 16), (181, 32)] {
        let sku_id = made(&format!("SB-{days}"), "Seating", days);
        shelf(&app, &sku_id, &showroom, quantity, "40.00");
    }
    let back = made("SB-BACK", "Tables", 400);
    shelf(&app, &back, &showroom, 5, "40.00");
    for age in [300, 70] {
        let order = insert(
            &app,
            "purchase_orders",
            json!({
                "po_number": format!("PO-SB-{age}"),
                "supplier_id": supplier,
                "status": "received",
                "received_at": ago(age),
            }),
        );
        let line = json!({"po_id": order, "sku_id": back, "qty": 1});
        insert(&app, "po_lines", line);
    }

    let data = widget(&owner, "stock-age", &[]).await;
    let rows: BTreeMap<&str, &Value> = list(&data["items"])
        .iter()
        .map(|row| (text(&row["category"]), &row["units"]))
        .collect();
    let (seating, tables) = (json!([1.0, 6.0, 24.0, 32.0]), json!([0.0, 5.0, 0.0, 0.0]));
    assert_eq!(rows, [("Seating", &seating), ("Tables", &tables)].into());
}

#[actix_web::test]
async fn saved_layout_skips_positional_widgets_and_preserves_the_first_valid_object() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    owner.put(LAYOUT, json!({"widgets":[]})).await.expect(200);
    let widgets = json!([["sales", "m"], {"key":"sales","size":"l"}, {"key":"sales","size":"s"}]);
    assert_eq!(
        app.sql(
            "UPDATE home_layouts SET widgets = $2::jsonb WHERE user_id = $1::uuid",
            &[&owner_id(&app), &widgets.to_string()],
        ),
        1
    );
    let layout = owner.get(LAYOUT).await.expect(200);
    assert_eq!(layout["widgets"], json!([{"key":"sales","size":"l"}]));
}

#[actix_web::test]
async fn saved_layout_accepts_whole_number_text_and_defaults_an_invalid_rule_as_a_unit() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    owner.put(LAYOUT, json!({"widgets":[]})).await.expect(200);
    for (text, expected) in [
        ("0+5", None),
        ("0_+5", None),
        ("0-00", None),
        ("-0", Some(0)),
        ("-1", None),
        ("5.0", Some(5)),
        ("1_0", Some(10)),
        (" +0009.00 ", Some(9)),
        ("1.5", None),
        ("1__0", None),
        ("100", None),
        ("1e1", None),
    ] {
        let rule = json!({"max_on_hand":text,"days":90,"include_do_not_reorder":true});
        assert_eq!(
            app.sql(
                "UPDATE home_layouts SET running_low = $2::jsonb WHERE user_id = $1::uuid",
                &[&owner_id(&app), &rule.to_string()],
            ),
            1
        );
        let layout = owner.get(LAYOUT).await.expect(200);
        let expected_rule = match expected {
            Some(max) => json!({"max_on_hand":max,"days":90,"include_do_not_reorder":true}),
            None => json!({"max_on_hand":2,"days":60,"include_do_not_reorder":false}),
        };
        assert_eq!(layout["running_low"], expected_rule, "{text}");
    }
}

#[actix_web::test]
async fn test_layout_is_per_person_and_drops_retired_widgets() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let default = owner.get(LAYOUT).await.json();
    assert_eq!(
        default,
        json!({
            "widgets": null,
            "running_low": {"max_on_hand": 2, "days": 60, "include_do_not_reorder": false},
        })
    );
    let sales = json!({"key": "sales", "size": "l"});
    let to_order = json!({"key": "to-order", "size": "m"});
    let layout = json!({
        "widgets": [sales, to_order],
        "running_low": {"max_on_hand": 4, "days": 90, "include_do_not_reorder": true},
    });
    // Saving again replaces the one row.
    for _ in 0..2 {
        let saved = owner.put(LAYOUT, layout.clone()).await.expect(200);
        assert_eq!(saved, layout);
    }
    assert_eq!(owner.get(LAYOUT).await.json(), layout);

    let retired = json!([
        {"key": "retired", "size": "m"},
        {"key": "cash", "size": "xl"},
        sales,
        to_order,
    ]);
    let owner_id = owner_id(&app);
    let changed = app.sql(
        "UPDATE home_layouts SET widgets = $2::jsonb, running_low = $3::jsonb WHERE user_id = $1::uuid",
        &[&owner_id, &retired.to_string(), r#"{"days": 7}"#],
    );
    assert_eq!(changed, 1);
    assert_eq!(
        owner.get(LAYOUT).await.json(),
        json!({"widgets": layout["widgets"], "running_low": default["running_low"]})
    );

    for bad in [
        json!({"widgets": [{"key": "sales", "size": "s"}, {"key": "sales", "size": "m"}]}),
        json!({"widgets": [{"key": "unknown", "size": "s"}]}),
        json!({"running_low": {"days": 45}}),
        json!({"user_id": owner_id}),
    ] {
        let response = owner.put(LAYOUT, bad.clone()).await;
        assert_eq!(response.status(), 422, "{bad}");
        if bad["running_low"]["days"] == 45 {
            assert_eq!(
                response.json(),
                json!({"detail": [{
                    "type": "literal_error",
                    "loc": ["body", "running_low", "days"],
                    "msg": "Input should be 30, 60, 90 or 180",
                    "input": 45,
                    "ctx": {"expected": "30, 60, 90 or 180"},
                }]})
            );
        }
    }

    let till = app.staff("home-layout@example.com", "till").await;
    assert_eq!(till.get(LAYOUT).await.json(), default);
    till.put(LAYOUT, json!({"widgets": []})).await.expect(200);
    let rows = app.rows(
        "SELECT jsonb_array_length(widgets) AS widgets FROM home_layouts ORDER BY 1",
        &[],
    );
    // Reading dropped the retired widgets from the answer, not from what was stored.
    assert_eq!(rows, [json!({"widgets": 0}), json!({"widgets": 4})]);
}

#[actix_web::test]
async fn test_query_count_does_not_grow_with_products() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let shop = shop(&app, false).await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let customer = create_customer(&owner, "Layby Customer").await;

    let grow = async |prefix: &str| {
        let skus: Vec<String> = (1..4)
            .map(|n| product(&app, &format!("{prefix}-{n}"), json!({"lead_time_days": n})))
            .collect();
        for sku_id in &skus {
            shelf(&app, sku_id, &showroom, 1, "40.00");
        }
        let lines: Vec<_> = skus.iter().map(|id| (id.as_str(), 2, 0, "10")).collect();
        let number = format!("SO-{prefix}");
        order(&app, &customer, &number, &lines, "5", json!({}));
        let sold: Vec<_> = skus.iter().map(|id| (id.as_str(), 1)).collect();
        invoice(&owner, &customer, &day(-1), &sold).await;
        let items: Vec<Value> = skus.iter().map(|id| waiting(id, 1, 5)).collect();
        let report = json!({"items": items});
        shop.put(STOCK_REQUESTS, report).await.expect(200);
    };
    let read_all = async || {
        app.take_statements();
        for name in WIDGETS {
            widget(&owner, name, &[]).await;
        }
        let statements = app.take_statements();
        let counted = |sql: &&String| !sql.starts_with("SAVEPOINT") && !sql.starts_with("RELEASE");
        statements.iter().filter(counted).count()
    };

    grow("QC-A").await;
    read_all().await; // warm per-process caches before counting
    let few = read_all().await;
    assert!(few > 0);
    grow("QC-B").await;
    grow("QC-C").await;
    assert_eq!(read_all().await, few);
}

#[actix_web::test]
async fn test_another_business_stays_out() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let team_id = app.add_team("neighbour-home");
    let theirs = |table: &str, mut columns: Value| {
        columns["team_id"] = json!(team_id);
        insert(&app, table, columns)
    };
    let location = json!({"name": "Neighbour", "type": "showroom"});
    let location = theirs("locations", location);
    // Python keeps the customer in the home business, which production's keys refuse.
    let customer = theirs("customers", json!({"name": "Layby Customer"}));
    let sku_id = product(&app, "NB-SOFA", json!({"team_id": team_id}));
    let stock = json!({"sku_id": sku_id, "location_id": location, "on_hand": 3});
    theirs("location_stock", stock);
    let columns = json!({"team_id": team_id});
    let lines = [(sku_id.as_str(), 2, 0, "10")];
    order(&app, &customer, "SO-NB", &lines, "0", columns);
    let report =
        json!([{"sku_id": sku_id, "waiting": 4, "oldest_at": "2026-12-01T00:00:00+00:00"}]);
    app.sql(
        "INSERT INTO storefront_stock_request_reports (id, team_id, received_at, items)
         VALUES (gen_random_uuid(), $1::uuid, now(), $2::jsonb)",
        &[&team_id.to_string(), &report.to_string()],
    );

    assert_eq!(
        widget(&owner, "needs-ordering", &[]).await,
        json!({"items": [], "shoppers_as_of": null})
    );
    let age = widget(&owner, "stock-age", &[]).await;
    assert_eq!(age["items"], json!([]));
    let orders = widget(&owner, "orders-in-progress", &[]).await;
    assert_eq!(orders["items"], json!([]));
}

#[actix_web::test]
async fn test_home_uses_persisted_shop_demand_at_the_shop_date() {
    let app = TestApp::new().await;
    app.fakes().clock.freeze("2026-03-16T22:30:00Z");
    let owner = app.owner().await;
    let sofa = product(&app, "HOME-REQUEST", json!({}));
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let customer = create_customer(&owner, "Home order").await;
    shelf(&app, &sofa, &showroom, 1, "10.00");
    let document = order(
        &app,
        &customer,
        "SO-HOME-REQUEST",
        &[(&sofa, 1, 0, "20")],
        "12.34",
        json!({"created_at": "2026-03-14T22:30:00"}),
    );
    let report = json!([
        {"sku_id": sofa, "waiting": 2, "oldest_at": "2026-03-13T23:30:00+00:00"},
        {"sku_id": "retired-key", "waiting": 10}
    ]);
    app.sql(
        "INSERT INTO storefront_stock_request_reports (id, team_id, received_at, items)
         VALUES (gen_random_uuid(), $1::uuid, '2026-03-16T22:15:00Z', $2::jsonb)",
        &[&app.team_id().to_string(), &report.to_string()],
    );
    let answer = widget(&owner, "needs-ordering", &[]).await;
    assert_eq!(answer["shoppers_as_of"], "2026-03-16T22:15:00Z");
    let item = &answer["items"][0];
    assert_eq!(list(&answer["items"]).len(), 1);
    assert_eq!(item["sku_id"], sofa);
    assert_eq!(item["shoppers_waiting"], 2);
    assert_eq!(item["oldest_wait_days"], 3);
    assert_eq!(item["sold_qty"].as_f64(), Some(1.0));
    assert_eq!(item["covered_qty"].as_f64(), Some(1.0));
    assert_eq!(item["to_order_qty"].as_f64(), Some(1.0));
    assert_eq!(item["deposits_zar"], "12.34");
    assert_eq!(item["documents"][0]["id"], document);
    assert_eq!(item["documents"][0]["days_waiting"], 2);
}

#[actix_web::test]
async fn test_home_layout_over_loopback_validates_and_resets_to_sql_null() {
    use std::{net::TcpListener, time::Duration};

    let app = TestApp::new().await;
    let token = app.token_for(OWNER_EMAIL).sign();
    let state = app.state().clone();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let path = format!("http://{}{LAYOUT}", listener.local_addr().unwrap());
    let server = actix_web::HttpServer::new(move || firstout_backend::app::create(state.clone()))
        .workers(1)
        .disable_signals()
        .listen(listener)
        .unwrap()
        .run();
    let handle = server.handle();
    let serving = actix_web::rt::spawn(server);
    let http = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(8))
        .build()
        .unwrap();
    assert_eq!(
        http.get(&path)
            .header("host", "test")
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    let put = |body: Value| {
        http.put(&path)
            .header("host", "test")
            .bearer_auth(&token)
            .json(&body)
    };
    let layout = json!({
        "widgets": [{"key": "sales", "size": "l"}],
        "running_low": {"max_on_hand": 0, "days": 180, "include_do_not_reorder": false}
    });
    let saved = put(layout.clone()).send().await.unwrap();
    assert_eq!(saved.status(), 200);
    assert_eq!(saved.json::<Value>().await.unwrap(), layout);
    let duplicate = put(json!({"widgets": [layout["widgets"][0], layout["widgets"][0]]}))
        .send()
        .await
        .unwrap();
    assert_eq!(duplicate.status(), 422);
    let fault = duplicate.json::<Value>().await.unwrap();
    assert_eq!(fault["detail"][0]["loc"], json!(["body", "widgets"]));
    assert_eq!(
        fault["detail"][0]["msg"],
        "Value error, Each widget can be on the page once"
    );
    let reset = put(json!({"widgets": null})).send().await.unwrap();
    assert_eq!(reset.status(), 200);
    assert_eq!(
        reset.json::<Value>().await.unwrap(),
        json!({"widgets": null, "running_low": {"max_on_hand": 2, "days": 60, "include_do_not_reorder": false}})
    );
    assert_eq!(
        app.rows("SELECT widgets IS NULL AS cleared FROM home_layouts", &[]),
        [json!({"cleared": true})]
    );
    handle.stop(true).await;
    serving.await.unwrap().unwrap();
}

#[actix_web::test]
async fn test_home_needs_ordering_query_count_is_constant_for_persisted_reports() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let team = app.team_id().to_string();
    let mut items = Vec::new();
    let mut publish = |count: usize| {
        for index in items.len()..count {
            let sku_id = product(&app, &format!("HOME-REPORT-{index}"), json!({}));
            items.push(json!({"sku_id": sku_id, "waiting": 1, "oldest_at": ago(5)}));
        }
        let items = Value::Array(items.clone()).to_string();
        app.sql(
            "INSERT INTO storefront_stock_request_reports (id, team_id, received_at, items)
             VALUES (gen_random_uuid(), $1::uuid, now(), $2::jsonb)
             ON CONFLICT (team_id) DO UPDATE SET items = EXCLUDED.items",
            &[&team, &items],
        );
    };
    let read = async |count| {
        app.take_statements();
        let data = widget(&owner, "needs-ordering", &[]).await;
        assert_eq!(list(&data["items"]).len(), count);
        let statements = app.take_statements();
        statements
            .iter()
            .filter(|sql| !sql.starts_with("SAVEPOINT") && !sql.starts_with("RELEASE"))
            .count()
    };
    publish(1);
    read(1).await;
    let one = read(1).await;
    publish(24);
    assert!(one > 0);
    assert_eq!(read(24).await, one);
}
