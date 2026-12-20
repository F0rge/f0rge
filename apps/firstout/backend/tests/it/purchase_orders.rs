//! S4 purchase orders, packing sheet, transit, land, receive, inventory tests.

use std::{collections::BTreeSet, fs, path::PathBuf};

use actix_web::http::Method;
use rust_decimal::Decimal;
use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        ledger::list,
        locations::location,
        parties::create_party,
        purchase_orders::{
            hide_after_commit, land_order, landing_form, order_line, order_path, raise_order,
            receive_order, ship_order,
        },
        purchasing::{MINIMAL_PDF, create_supplier},
        skus::sku,
        stock::inventory_row,
        values::{dec, decimal, text},
    },
    pdf, row,
};

async fn packing_sheet(client: &Client, order: &Value) -> Vec<u8> {
    let path = format!("{}/packing-sheet", order_path(order));
    let sheet = client.get(&path).await;
    assert_eq!(sheet.status(), 200, "{}", sheet.text());
    sheet.bytes().to_vec()
}

#[actix_web::test]
async fn test_packing_sheet_pdf_embeds_logo_when_configured() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier_id = create_supplier(&owner, "Logo Pack Supplier").await;
    let item = sku("PACK-LOGO-REF").create(&owner).await;
    let lines = json!([order_line(&item, 1, "50.00")]);
    let order = raise_order(&owner, &supplier_id, lines).await;

    let before_logo = packing_sheet(&owner, &order).await;

    // 40 by 30 pixels of one colour, Python's `_tiny_jpeg`.
    let logo = include_bytes!("fixtures/logo.jpg");
    let upload = owner
        .request(Method::POST, "/api/v1/settings/logo")
        .multipart(&[], &[("logo", "logo.jpg", "image/jpeg", logo)]);
    upload.send().await.expect(200);

    let with_logo = packing_sheet(&owner, &order).await;
    assert!(with_logo.len() > before_logo.len());
}

#[actix_web::test]
async fn test_packing_sheet_carton_count_when_gt_one() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier_id = create_supplier(&owner, "Carton Pack Supplier").await;
    let item = sku("PACK-CARTON-REF")
        .with("name", "Carton Sofa")
        .create(&owner)
        .await;
    let path = format!("/api/v1/skus/{}", text(&item["id"]));
    owner
        .patch(&path, json!({"carton_count": 3}))
        .await
        .expect(200);

    let lines = json!([order_line(&item, 2, "80.00")]);
    let order = raise_order(&owner, &supplier_id, lines).await;
    // Receiving counts cartons from the order's own lines, without loading the catalogue.
    let cartons: Vec<_> = list(&order["lines"])
        .iter()
        .map(|line| &line["carton_count"])
        .collect();
    assert_eq!(cartons, [&json!(3)]);

    let printed = pdf::text(&packing_sheet(&owner, &order).await);
    for part in ["Qty: 2", "Cartons: 2", "3", "6"] {
        assert!(printed.contains(part), "{part:?} missing from {printed}");
    }
}

#[actix_web::test]
async fn test_on_water_updates_inventory_not_on_hand() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier_id = create_supplier(&owner, "Water Supplier").await;
    let item = sku("WATER-REF").create(&owner).await;
    let lines = json!([order_line(&item, 4, "10.00")]);
    let order = raise_order(&owner, &supplier_id, lines).await;

    let on_water = ship_order(&owner, &order).await;
    assert_eq!(on_water["status"], "on_water");

    let stock = inventory_row(&owner, text(&item["id"])).await;
    assert_eq!(stock["on_order"].as_f64(), Some(4.0));
    assert_eq!(stock["on_hand"].as_f64(), Some(0.0));
    assert_eq!(stock["sellable"], false);
    for place in list(&stock["locations"]) {
        assert_eq!(place["on_hand"].as_f64(), Some(0.0), "{place}");
    }
}

#[actix_web::test]
async fn test_land_allocation_math() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier_id = create_supplier(&owner, "Land Supplier").await;
    let first = sku("LAND-1").create(&owner).await;
    let second = sku("LAND-2").create(&owner).await;
    let lines = json!([
        order_line(&first, 2, "100.00"),
        order_line(&second, 3, "50.00")
    ]);
    let order = raise_order(&owner, &supplier_id, lines).await;
    ship_order(&owner, &order).await;

    let form = landing_form(
        "20.00",
        ["FAC-1", "1000.00", "USD"],
        ["FRE-1", "500.00", "ZAR"],
        ["CLR-1", "200.00", "USD"],
    );
    let landed = land_order(&owner, &order, &form).await.expect(200);
    assert_eq!(landed["status"], "landed");
    let cost = |item: &Value| {
        let line = row(&landed["lines"], "sku_id", text(&item["id"]));
        decimal(&line["unit_cost_zar"])
    };
    assert_eq!(cost(&first), dec("7000.0000"));
    assert_eq!(cost(&second), dec("3500.0000"));
}

#[actix_web::test]
async fn fx_core_6_landing_persists_python_cost_at_a_rounding_tie() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier_id = create_supplier(&owner, "Landed rounding supplier").await;
    let first = sku("LAND-TIE-1").create(&owner).await;
    let second = sku("LAND-TIE-2").create(&owner).await;
    let lines = json!([
        order_line(&first, 72, "0.0007"),
        order_line(&second, 176, "0.0005"),
    ]);
    let order = raise_order(&owner, &supplier_id, lines).await;
    ship_order(&owner, &order).await;

    let form = landing_form(
        "1.00",
        ["TIE-FAC", "77211.61", "ZAR"],
        ["TIE-FRE", "0.01", "ZAR"],
        ["TIE-CLR", "0.01", "ZAR"],
    );
    land_order(&owner, &order, &form).await.expect(200);
    // The legacy landing reply still holds the unrounded amounts in its identity map.
    let landed = owner.get(&order_path(&order)).await.expect(200);
    for (item, expected) in [(first, "390.5213"), (second, "278.9438")] {
        let line = row(&landed["lines"], "sku_id", text(&item["id"]));
        assert_eq!(line["unit_cost_zar"], expected);
    }
}

#[actix_web::test]
async fn landing_rounds_once_on_the_way_to_storage() {
    struct Shipment {
        clearance: &'static str,
        lines: &'static [(i64, &'static str, &'static str)],
        wire_costs: &'static [&'static str],
        receive: bool,
    }

    let shipments = [
        Shipment {
            clearance: "5.5550573082489146164978292325",
            lines: &[(4, "0.0691", "0.0573"), (59, "0.1088", "0.0903")],
            wire_costs: &[
                "0.05734999999999999999999999998",
                "0.09029927641099855282199710563",
            ],
            receive: true,
        },
        Shipment {
            clearance: "5293916.468",
            lines: &[
                (350, "0.0001", "384.5088"),
                (199, "0.0017", "6536.6488"),
                (223, "0.0045", "17302.8938"),
            ],
            wire_costs: &[
                "384.508750000000000000",
                "6536.64875000000000000",
                "17302.89375000000000000",
            ],
            receive: false,
        },
        Shipment {
            clearance: "77211.628",
            lines: &[(72, "0.0007", "390.5213"), (176, "0.0005", "278.9438")],
            wire_costs: &["390.5212500000000000000", "278.9437500000000000000"],
            receive: false,
        },
        Shipment {
            clearance: "0.0080500000000000000000000001",
            lines: &[(1, "1.00", "0.0101")],
            wire_costs: &["0.0100500000000000000000000001"],
            receive: false,
        },
        Shipment {
            clearance: "0.0080499999999999999999999999",
            lines: &[(1, "1.00", "0.0100")],
            wire_costs: &["0.0100499999999999999999999999"],
            receive: false,
        },
        Shipment {
            clearance: "0.001",
            lines: &[
                (1, "0.0001", "0.0000"),
                (999_999_999, "99999999999999.9999", "0.0000"),
            ],
            wire_costs: &[
                "3.000000003000000006000000003E-30",
                "3.000000003000000003E-12",
            ],
            receive: false,
        },
    ];

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_supplier(&owner, "Precision supplier").await;
    let location = app.location_id(&owner, "Kramerville").await;
    for (index, shipment) in shipments.iter().enumerate() {
        let mut lines = Vec::new();
        let mut items = Vec::new();
        for (line, &(qty, price, _)) in shipment.lines.iter().enumerate() {
            let item = sku(&format!("LAND-PRECISION-{index}-{line}"))
                .create(&owner)
                .await;
            lines.push(order_line(&item, qty, price));
            items.push(item);
        }
        let order = raise_order(&owner, &supplier, json!(lines)).await;
        ship_order(&owner, &order).await;
        let form = landing_form(
            "1",
            ["PRECISION-FACTORY", "0.001", "USD"],
            ["PRECISION-FREIGHT", "0.001", "ZAR"],
            ["PRECISION-CLEARANCE", shipment.clearance, "ZAR"],
        );
        let landed = land_order(&owner, &order, &form).await.expect(200);
        assert_eq!(landed["status"], "landed");
        assert_eq!(landed["fx_to_zar"], "1");
        assert_eq!(landed["bills"], json!([]));
        for (item, expected) in items.iter().zip(shipment.wire_costs) {
            let sku_id = text(&item["id"]);
            let line = row(&landed["lines"], "sku_id", sku_id);
            assert_eq!(
                line["unit_cost_zar"], *expected,
                "POST, shipment {index}, SKU {sku_id}"
            );
        }
        let stored = owner.get(&order_path(&order)).await.expect(200);
        assert_eq!(stored["fx_to_zar"], "1.000000");
        assert_eq!(list(&stored["bills"]).len(), 3);
        for (item, &(qty, _, expected)) in items.iter().zip(shipment.lines) {
            let sku_id = text(&item["id"]);
            let landed_line = row(&landed["lines"], "sku_id", sku_id);
            let line = row(&stored["lines"], "id", text(&landed_line["id"]));
            assert_eq!(
                line["unit_cost_zar"], expected,
                "shipment {index}, SKU {sku_id}, qty {qty}"
            );
            assert_linked_cost_audit(&app, &order, line, "land", expected);
        }
        if shipment.receive {
            receive_order(&owner, &order, &location).await.expect(200);
            for (item, &(qty, _, expected)) in items.iter().zip(shipment.lines) {
                let stock = inventory_row(&owner, text(&item["id"])).await;
                let location_stock = row(&stock["locations"], "location_id", &location);
                assert_eq!(location_stock["on_hand"].as_f64(), Some(qty as f64));
                assert_eq!(location_stock["unit_cost_zar"], expected);
                let line = row(&landed["lines"], "sku_id", text(&item["id"]));
                assert_linked_cost_audit(&app, &order, line, "receive", expected);
            }
        }
    }
}

const PURCHASE_ORDER_ROUTE: &str = "/api/v1/purchase-orders/{po_id}";
const LAND_PURCHASE_ORDER_ROUTE: &str = "/api/v1/purchase-orders/{po_id}/land";

fn record_response_decimal(method: &str, path: &str, status: u16, pointer: &str, body: &Value) {
    let value = body.pointer(pointer).unwrap();
    eprintln!(
        "response-money-sample {}",
        json!({"method":method, "path":path, "status":status, "pointer":pointer, "value":value})
    );
}

#[actix_web::test]
async fn purchase_order_create_and_edit_keep_legacy_price_spelling() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_supplier(&owner, "Precision wire supplier").await;
    let first = sku("WIRE-PRICE-FIRST").create(&owner).await;
    let other = sku("WIRE-PRICE-OTHER").create(&owner).await;
    let last = sku("WIRE-PRICE-LAST").create(&owner).await;
    let new = sku("WIRE-PRICE-NEW").create(&owner).await;
    let path = "/api/v1/purchase-orders";

    let duplicate = json!({
        "supplier_id": supplier,
        "lines": [order_line(&first, 1, "10.00"), order_line(&first, 2, "2.34567")],
    });
    let rejected = owner.post(path, duplicate).await.expect(400);
    assert_eq!(
        rejected,
        json!({"detail":"Duplicate SKU lines are not allowed"})
    );
    assert!(
        app.rows(
            "SELECT id FROM purchase_orders WHERE supplier_id = $1::uuid",
            &[&supplier]
        )
        .is_empty()
    );

    let single = raise_order(&owner, &supplier, json!([order_line(&first, 1, "2e+2")])).await;
    assert_eq!(single["lines"][0]["factory_unit_amount"], "2E+2");
    let stored = owner.get(&order_path(&single)).await.expect(200);
    assert_eq!(stored["lines"][0]["factory_unit_amount"], "200.0000");
    assert_eq!(single["lines"][0]["unit_cost_zar"], Value::Null);
    let price = "/lines/0/factory_unit_amount";
    record_response_decimal("post", path, 201, price, &single);
    record_response_decimal("post", path, 201, "/lines/0/unit_cost_zar", &single);
    record_response_decimal("get", PURCHASE_ORDER_ROUTE, 200, price, &stored);

    let lines = json!([
        order_line(&first, 2, "10.00"),
        order_line(&other, 3, "2.34567"),
        order_line(&last, 4, "3.4567890"),
    ]);
    let order = owner
        .post(
            path,
            json!({
                "supplier_id":supplier, "submit_for_approval":true, "lines":lines
            }),
        )
        .await
        .expect(201);
    let path = order_path(&order);
    let ids = [&first, &other, &last]
        .map(|sku| text(&row(&order["lines"], "sku_id", text(&sku["id"]))["id"]).to_owned());
    let prices = |order: &Value, ids: &[String], expected: &[&str]| {
        assert_eq!(list(&order["lines"]).len(), ids.len());
        for (id, price) in ids.iter().zip(expected) {
            assert_eq!(
                row(&order["lines"], "id", id)["factory_unit_amount"],
                *price,
                "{id}"
            );
        }
    };
    prices(&order, &ids, &["10.0000", "2.3457", "3.4567890"]);
    prices(
        &owner.get(&path).await.expect(200),
        &ids,
        &["10.0000", "2.3457", "3.4568"],
    );

    let edited = owner
        .patch(
            &path,
            json!({"lines":[
                {"id":ids[2],"sku_id":last["id"],"qty":4,"factory_unit_amount":"3.456800"},
                order_line(&new, 5, "6.234567"),
                {"id":ids[0],"sku_id":first["id"],"qty":2,"factory_unit_amount":"10.0"},
                {"id":ids[1],"sku_id":other["id"],"qty":3,"factory_unit_amount":"2.112239"},
            ]}),
        )
        .await
        .expect(200);
    let mut ids = Vec::from(ids);
    ids.push(text(&row(&edited["lines"], "sku_id", text(&new["id"]))["id"]).to_owned());
    prices(&edited, &ids, &["10.0", "2.112239", "3.456800", "6.2346"]);
    prices(
        &owner.get(&path).await.expect(200),
        &ids,
        &["10.0000", "2.1122", "3.4568", "6.2346"],
    );
}

#[actix_web::test]
async fn test_land_rejects_mixed_foreign_currencies_and_allows_corrected_retry() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = json!({"name": "Euro Supplier", "default_currency": "EUR"});
    let supplier = create_party(&owner, "suppliers", supplier).await;
    let item = sku("EURO-R").create(&owner).await;
    let lines = json!([order_line(&item, 2, "100.00")]);
    let order = raise_order(&owner, text(&supplier["id"]), lines).await;
    ship_order(&owner, &order).await;

    // Without a factory currency the factory bill is in the supplier's.
    let form = |freight_currency: &'static str| {
        [
            ("fx_to_zar", "20.00"),
            ("factory_invoice_number", "EUR-FAC"),
            ("factory_amount", "200.00"),
            ("freight_invoice_number", "EUR-FRE"),
            ("freight_amount", "50.00"),
            ("freight_currency", freight_currency),
            ("clearance_invoice_number", "ZAR-CLR"),
            ("clearance_amount", "300.00"),
            ("clearance_currency", "ZAR"),
        ]
    };
    let rejected = land_order(&owner, &order, &form(" usd ")).await;
    assert_eq!(rejected.status(), 400, "{}", rejected.text());
    assert_eq!(
        rejected.json()["detail"],
        "One exchange rate can only convert one foreign currency."
    );
    let current = owner.get(&order_path(&order)).await.json();
    assert_eq!(current["status"], "on_water");
    assert_eq!(current["bills"], json!([]));
    assert_eq!(current["lines"][0].get("unit_cost_zar"), Some(&Value::Null));

    let corrected = land_order(&owner, &order, &form(" eur ")).await;
    let landed = corrected.expect(200);
    assert_eq!(landed["status"], "landed");
    assert_eq!(
        decimal(&landed["lines"][0]["unit_cost_zar"]),
        dec("2650.0000")
    );
}

#[actix_web::test]
async fn test_receive_before_land_returns_409() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier_id = create_supplier(&owner, "Early Recv Supplier").await;
    let item = sku("EARLY-R").create(&owner).await;
    let lines = json!([order_line(&item, 2, "10.00")]);
    let order = raise_order(&owner, &supplier_id, lines).await;
    let bedford_id = app.location_id(&owner, "Bedfordview").await;

    let received = receive_order(&owner, &order, &bedford_id).await;
    assert_eq!(received.status(), 409, "{}", received.text());

    let inventory = owner.get("/api/v1/inventory").await.json();
    for stock in list(&inventory) {
        if stock["sku_id"] == item["id"] {
            assert_eq!(stock["on_hand"].as_f64(), Some(0.0));
        }
    }
}

#[actix_web::test]
async fn test_receive_into_archived_location_returns_409() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier_id = create_supplier(&owner, "Arch Supplier").await;
    let item = sku("ARCH-R").create(&owner).await;
    let lines = json!([order_line(&item, 1, "10.00")]);
    let order = raise_order(&owner, &supplier_id, lines).await;
    ship_order(&owner, &order).await;
    let form = landing_form(
        "18.00",
        ["F", "100.00", "USD"],
        ["FR", "10.00", "ZAR"],
        ["CL", "5.00", "USD"],
    );
    land_order(&owner, &order, &form).await.expect(200);

    let place = location("Archive for PO").showroom().create(&owner).await;
    let place_id = text(&place["id"]);
    owner
        .patch(
            &format!("/api/v1/locations/{place_id}"),
            json!({"is_archived": true}),
        )
        .await
        .expect(200);

    let warehouse = app.staff("warehouse-po@example.com", "warehouse").await;
    let received = receive_order(&warehouse, &order, place_id).await;
    assert_eq!(received.status(), 409, "{}", received.text());
}

/// Python lands this test's orders with a freight and a clearance of 0.00. Production's
/// `ck_landing_bills_amount` refuses that, which the Python answers with a 500; its test schema
/// has no such check. So the order is first landed as in Python, and then for the same total.
async fn land_for(owner: &Client, order: &Value, all_in_one: &str, factory: &str) -> Decimal {
    let zero = landing_form(
        "20.00",
        ["F", all_in_one, "USD"],
        ["FR", "0.00", "ZAR"],
        ["CL", "0.00", "USD"],
    );
    let broken = land_order(owner, order, &zero).await;
    assert_eq!(broken.status(), 500, "{}", broken.text());
    let unchanged = owner.get(&order_path(order)).await.expect(200);
    assert_eq!(unchanged["status"], "on_water");
    assert_eq!(unchanged["bills"], json!([]));

    // R10 of freight and USD 1 of clearance make up for the 1.50 less from the factory.
    assert_eq!(dec(factory) + dec("1.50"), dec(all_in_one));
    let form = landing_form(
        "20.00",
        ["F", factory, "USD"],
        ["FR", "10.00", "ZAR"],
        ["CL", "1.00", "USD"],
    );
    let landed = land_order(owner, order, &form).await.expect(200);
    decimal(&landed["lines"][0]["unit_cost_zar"])
}

#[actix_web::test]
async fn test_receive_blends_unit_cost_at_location() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier_id = create_supplier(&owner, "Blend Supplier").await;
    let item = sku("BLEND-R").create(&owner).await;
    let kramerville = app.location_id(&owner, "Kramerville").await;
    let warehouse = app.staff("warehouse-po@example.com", "warehouse").await;

    let lines = json!([order_line(&item, 2, "100.00")]);
    let first = raise_order(&owner, &supplier_id, lines).await;
    ship_order(&owner, &first).await;
    let first_cost = land_for(&owner, &first, "1000.00", "998.50").await;
    assert_eq!(first_cost, dec("10000.0000"));
    receive_order(&warehouse, &first, &kramerville)
        .await
        .expect(200);

    let lines = json!([order_line(&item, 3, "100.00")]);
    let second = raise_order(&owner, &supplier_id, lines).await;
    ship_order(&owner, &second).await;
    let second_cost = land_for(&owner, &second, "2250.00", "2248.50").await;
    assert_eq!(second_cost, dec("15000.0000"));
    receive_order(&warehouse, &second, &kramerville)
        .await
        .expect(200);

    let blend = (dec("2") * first_cost + dec("3") * second_cost) / dec("5");
    let stock = inventory_row(&owner, text(&item["id"])).await;
    assert_eq!(stock["on_hand"].as_f64(), Some(5.0));
    let place = row(&stock["locations"], "location_name", "Kramerville");
    assert_eq!(place["on_hand"].as_f64(), Some(5.0));
    assert_eq!(decimal(&place["unit_cost_zar"]), blend);
    assert_eq!(decimal(&place["unit_cost_zar"]), dec("13000.0000"));
}

/// The real Actix HTTP boundary with a restricted database and synthetic supplier and SKU.
#[actix_web::test]
async fn test_purchasing_over_loopback_persists_one_receipt() {
    use actix_web::HttpServer;
    use firstout_backend::app::create;
    use std::{net::TcpListener, time::Duration};

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_supplier(&owner, "Loopback supplier").await;
    let item = sku("LOOPBACK-PO").create(&owner).await;
    let location = app.location_id(&owner, "Kramerville").await;
    let sku_id = text(&item["id"]);
    let token = app.token_for("owner@example.com").sign();
    let state = app.state().clone();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = HttpServer::new(move || create(state.clone()))
        .workers(1)
        .disable_signals()
        .listen(listener)
        .unwrap()
        .run();
    let handle = server.handle();
    let serving = actix_web::rt::spawn(server);
    let mut headers = reqwest::header::HeaderMap::new();
    // The test tenant accepts this host; the dynamically allocated socket is only transport.
    headers.insert(
        reqwest::header::HOST,
        reqwest::header::HeaderValue::from_static("test"),
    );
    let http = reqwest::Client::builder()
        .default_headers(headers)
        .no_proxy()
        .timeout(Duration::from_secs(8))
        .build()
        .unwrap();
    let health = http
        .get(format!("{base}/api/v1/health"))
        .send()
        .await
        .unwrap();
    assert_eq!(health.status(), 200);

    let lines = json!([order_line(&item, 2, "10.00")]);
    let body = json!({"supplier_id": supplier, "lines": lines});
    let orders = format!("{base}/api/v1/purchase-orders");
    let refused = http.post(&orders).json(&body).send().await.unwrap();
    assert_eq!(refused.status(), 401);
    let created = http
        .post(&orders)
        .bearer_auth(&token)
        .json(&body)
        .send()
        .await
        .unwrap();
    let status = created.status();
    let response = created.text().await.unwrap();
    assert_eq!(status, 201, "{response}");
    let order: Value = serde_json::from_str(&response).unwrap();
    assert_eq!(order["status"], "open");
    assert_eq!(order["lines"][0]["factory_unit_amount"], "10.00");
    let stored = owner.get(&order_path(&order)).await.expect(200);
    assert_eq!(stored["lines"][0]["factory_unit_amount"], "10.0000");

    ship_order(&owner, &order).await;
    let form = landing_form(
        "1.00",
        ["FAC-LIVE", "20.00", "ZAR"],
        ["FRE-LIVE", "4.00", "ZAR"],
        ["CLR-LIVE", "2.00", "ZAR"],
    );
    let landed = land_order(&owner, &order, &form).await.expect(200);
    assert_eq!(landed["bills"], json!([]));
    let stored = owner.get(&order_path(&order)).await.expect(200);
    let kinds: Vec<_> = list(&stored["bills"])
        .iter()
        .map(|bill| text(&bill["kind"]))
        .collect();
    assert_eq!(kinds, ["factory", "freight", "clearance"]);

    let quantity = json!({"purchase_order_id": order["id"], "location_id": location});
    let receive = || {
        http.post(format!("{base}/api/v1/receive"))
            .bearer_auth(&token)
            .json(&quantity)
    };
    let received = receive().send().await.unwrap();
    assert_eq!(received.status(), 200);
    let received: Value = received.json().await.unwrap();
    assert_eq!(received["status"], "received");
    let refused = receive().send().await.unwrap();
    assert_eq!(refused.status(), 409);
    let error: Value = refused.json().await.unwrap();
    assert_eq!(error, json!({"detail":"Purchase order already received"}));

    let effects = app.rows("SELECT s.on_hand::text, s.unit_cost_zar::text,
        (SELECT count(*) FROM unit_cost_audit a WHERE a.sku_id = s.sku_id AND a.source = 'receive') AS receipts
        FROM location_stock s WHERE s.sku_id = $1::uuid AND s.location_id = $2::uuid", &[sku_id, &location]);
    assert_eq!(effects.len(), 1);
    assert_eq!(effects[0]["on_hand"], "2.0000");
    assert_eq!(effects[0]["unit_cost_zar"], "13.0000");
    assert_eq!(effects[0]["receipts"], 1);
    handle.stop(true).await;
    serving.await.unwrap().unwrap();
}

#[actix_web::test]
async fn test_landing_validates_first_cost_before_flushing_out_of_range_fx() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_supplier(&owner, "Landing validation order").await;
    let item = sku("LAND-VALIDATION").create(&owner).await;
    let order = raise_order(&owner, &supplier, json!([order_line(&item, 2, "10")])).await;
    let shipped = ship_order(&owner, &order).await;
    let storage_before = app.fakes().storage.calls();

    let form = landing_form(
        "1000000000000",
        ["FAC", "0", "ZAR"],
        ["FRE", "0", "ZAR"],
        ["CLR", "0", "ZAR"],
    );
    let response = land_order(&owner, &order, &form).await;
    assert_eq!(response.status(), 400, "{}", response.text());
    assert_eq!(response.detail(), "Computed unit cost must be positive");
    assert_eq!(app.fakes().storage.calls(), storage_before);
    let stored = owner.get(&order_path(&order)).await.expect(200);
    for field in ["status", "fx_to_zar", "lines", "bills"] {
        assert_eq!(stored[field], shipped[field], "{field}");
    }
    assert!(
        app.rows("SELECT id FROM unit_cost_audit WHERE source = 'land'", &[])
            .is_empty()
    );
}

#[actix_web::test]
async fn test_po_create_distinguishes_deferred_write_failure_from_response_read_failure() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_supplier(&owner, "PO write boundary supplier").await;
    let item = sku("PO-COMMIT-BOUNDARY").create(&owner).await;
    let body = json!({"supplier_id": supplier, "notes": "hidden after commit",
                     "lines": [order_line(&item, 2, "10")]});

    app.sql(
        "CREATE TABLE fixture_never_valid (id uuid PRIMARY KEY)",
        &[],
    );
    app.sql(
        "ALTER TABLE po_lines ADD CONSTRAINT fixture_deferred FOREIGN KEY (sku_id)
             REFERENCES fixture_never_valid (id) DEFERRABLE INITIALLY DEFERRED NOT VALID",
        &[],
    );
    let failed = owner.post("/api/v1/purchase-orders", body.clone()).await;
    assert_eq!(failed.status(), 500, "{}", failed.text());
    for table in ["purchase_orders", "po_lines"] {
        assert!(
            app.rows(&format!("SELECT id FROM {table}"), &[]).is_empty(),
            "{table}"
        );
    }

    app.sql("ALTER TABLE po_lines DROP CONSTRAINT fixture_deferred", &[]);
    hide_after_commit(
        &app,
        "purchase_orders",
        "purchase_orders",
        "id",
        "NEW.notes = 'hidden after commit'",
    );
    let failed = owner.post("/api/v1/purchase-orders", body).await;
    assert_eq!(failed.status(), 404, "{}", failed.text());
    assert_eq!(failed.detail(), "Purchase order not found");
    let stored = app.rows("SELECT status, notes FROM purchase_orders", &[]);
    assert_eq!(
        stored,
        [json!({"status": "open", "notes": "hidden after commit"})]
    );
    assert_eq!(app.rows("SELECT id FROM po_lines", &[]).len(), 1);
}

#[actix_web::test]
async fn test_po_mutations_stay_committed_if_the_response_cannot_reload() {
    for step in [
        "edit", "approve", "reject", "on-water", "land", "receive", "assign",
    ] {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let supplier = create_supplier(&owner, "PO response boundary").await;
        let item = sku("PO-RELOAD-BOUNDARY").create(&owner).await;
        let sku_id = text(&item["id"]);
        let lines = if step == "assign" {
            json!([{"description": "Unlinked", "supplier_code": "UNLINKED", "qty": 2, "factory_unit_amount": "10"}])
        } else {
            json!([order_line(&item, 2, "10")])
        };
        let pending = ["edit", "approve", "reject", "assign"].contains(&step);
        let order = owner
            .post(
                "/api/v1/purchase-orders",
                json!({
                    "supplier_id": supplier, "submit_for_approval": pending, "lines": lines
                }),
            )
            .await
            .expect(201);
        let path = order_path(&order);
        let id = text(&order["id"]);
        let form = landing_form(
            "1",
            ["FACT", "20", "ZAR"],
            ["FR", "4", "ZAR"],
            ["CL", "2", "ZAR"],
        );
        if ["land", "receive"].contains(&step) {
            ship_order(&owner, &order).await;
        }
        if step == "receive" {
            land_order(&owner, &order, &form).await.expect(200);
        }
        let status = match step {
            "approve" => "open",
            "reject" => "rejected",
            "on-water" => "on_water",
            "land" => "landed",
            "receive" => "received",
            _ => "pending_approval",
        };
        if step == "edit" {
            hide_after_commit(
                &app,
                "purchase_orders",
                "purchase_orders",
                "id",
                "NEW.notes = 'changed before reload'",
            );
        } else if step == "assign" {
            hide_after_commit(
                &app,
                "purchase_orders",
                "po_lines",
                "po_id",
                "NEW.sku_id IS NOT NULL",
            );
        } else {
            hide_after_commit(
                &app,
                "purchase_orders",
                "purchase_orders",
                "id",
                &format!("NEW.status = '{status}'"),
            );
        }
        let response = match step {
            "edit" => owner.patch(&path, json!({"notes": "changed before reload",
                "lines": [{"id": order["lines"][0]["id"], "sku_id": sku_id, "qty": 3, "factory_unit_amount": "11"}]})).await,
            "assign" => {
                let line = text(&order["lines"][0]["id"]);
                owner.post(&format!("{path}/lines/{line}/sku"), json!({
                    "our_ref": "NEW-RELOAD-SKU", "our_barcode": "NEW-RELOAD-BC",
                    "name": "New fixture", "design": "New fixture", "fabric": "Cotton"
                })).await
            }
            "land" => land_order(&owner, &order, &form).await,
            "receive" => {
                let location = app.location_id(&owner, "Bedfordview").await;
                receive_order(&owner, &order, &location).await
            }
            _ => owner.post(&format!("{path}/{step}"), Value::Null).await,
        };
        assert_eq!(response.status(), 404, "{step}: {}", response.text());
        let stored = app.rows(
            "SELECT status, notes FROM purchase_orders WHERE id = $1::uuid",
            &[id],
        );
        assert_eq!(stored[0]["status"], status, "{step}");
        match step {
            "edit" => {
                assert_eq!(stored[0]["notes"], "changed before reload");
                let lines = app.rows(
                    "SELECT qty, factory_unit_amount::text AS factory_unit_amount FROM po_lines WHERE po_id = $1::uuid",
                    &[id],
                );
                assert_eq!(lines[0]["qty"].as_f64(), Some(3.0));
                assert_eq!(decimal(&lines[0]["factory_unit_amount"]), dec("11"));
            }
            "on-water" => assert_eq!(
                inventory_row(&owner, sku_id).await["on_order"].as_f64(),
                Some(2.0)
            ),
            "land" | "receive" => {
                let audit = app.rows("SELECT new_cost_zar::text AS new_cost_zar FROM unit_cost_audit WHERE po_id = $1::uuid AND source::text = $2", &[id, step]);
                assert_eq!(audit.len(), 1);
                assert_eq!(decimal(&audit[0]["new_cost_zar"]), dec("13"));
                let linked =
                    linked_landing_pdf_paths(&app, &order, ["20.0000", "4.0000", "2.0000"]);
                assert_eq!(linked.len(), 3);
                assert_eq!(landing_pdf_paths(&app, &order), linked);
                if step == "receive" {
                    let stock = inventory_row(&owner, sku_id).await;
                    assert_eq!(stock["on_order"].as_f64(), Some(0.0));
                    assert_eq!(stock["on_hand"].as_f64(), Some(2.0));
                    assert!(
                        app.rows(
                            "SELECT id FROM journal_entries WHERE document_id = $1::uuid",
                            &[id]
                        )
                        .is_empty()
                    );
                }
            }
            "assign" => {
                let linked = app.rows("SELECT sku_id FROM po_lines WHERE po_id = $1::uuid", &[id]);
                let linked = text(&linked[0]["sku_id"]);
                let sku = app.rows(
                    "SELECT preferred_supplier_id FROM skus WHERE id = $1::uuid",
                    &[linked],
                );
                assert_eq!(sku[0]["preferred_supplier_id"], supplier);
                let price = app.rows("SELECT latest_price::text AS latest_price, supplier_sku FROM sku_supplier_prices WHERE sku_id = $1::uuid", &[linked]);
                assert_eq!(price[0]["supplier_sku"], "UNLINKED");
                assert_eq!(decimal(&price[0]["latest_price"]), dec("10"));
            }
            _ => {}
        }
    }
}

#[actix_web::test]
async fn test_later_receipt_line_refusal_rolls_back_earlier_stock_and_audit() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_supplier(&owner, "Receipt rollback supplier").await;
    let location = app.location_id(&owner, "Bedfordview").await;
    let first = sku("PO-ROLLBACK-A")
        .opening(&location, 3)
        .create(&owner)
        .await;
    let second = sku("PO-ROLLBACK-B")
        .opening(&location, 4)
        .create(&owner)
        .await;
    let order = raise_order(
        &owner,
        &supplier,
        json!([order_line(&first, 2, "10"), order_line(&second, 2, "10")]),
    )
    .await;
    ship_order(&owner, &order).await;
    let form = landing_form(
        "1",
        ["FACT", "40", "ZAR"],
        ["FR", "8", "ZAR"],
        ["CL", "4", "ZAR"],
    );
    let order = land_order(&owner, &order, &form).await.expect(200);
    let id = text(&order["id"]);
    let first_id = text(&order["lines"][0]["sku_id"]);
    let second_id = text(&order["lines"][1]["sku_id"]);
    app.sql(
        "UPDATE sku_stock SET on_order = 1 WHERE sku_id = $1::uuid",
        &[second_id],
    );
    let response = receive_order(&owner, &order, &location).await;
    assert_eq!(response.status(), 409, "{}", response.text());
    assert_eq!(response.detail(), "On-order quantity insufficient");
    assert_eq!(
        owner.get(&order_path(&order)).await.expect(200)["status"],
        "landed"
    );
    for (stock_id, ordered) in [(first_id, 2.0), (second_id, 1.0)] {
        let stock = inventory_row(&owner, stock_id).await;
        assert_eq!(stock["on_order"].as_f64(), Some(ordered));
        let opening = if stock_id == first["id"] { 3.0 } else { 4.0 };
        assert_eq!(stock["on_hand"].as_f64(), Some(opening));
    }
    assert!(
        app.rows(
            "SELECT id FROM unit_cost_audit WHERE po_id = $1::uuid AND source = 'receive'",
            &[id]
        )
        .is_empty()
    );
}

fn assert_linked_cost_audit(app: &TestApp, order: &Value, line: &Value, source: &str, cost: &str) {
    let events = app.rows(
        "SELECT new_cost_zar::text AS cost, sku_id FROM unit_cost_audit
         WHERE po_id = $1::uuid AND po_line_id = $2::uuid AND source::text = $3",
        &[text(&order["id"]), text(&line["id"]), source],
    );
    assert_eq!(
        events,
        [json!({"cost":cost, "sku_id":line["sku_id"]})],
        "{source}"
    );
}

#[actix_web::test]
async fn landing_fx_context_reaches_storage_and_first_receipt() {
    const NEAR_TIE: &str = "1.0004999999999999999999999989";
    const SMALL: &str = "0.1000000000000000000000000005";
    const TIE: &str = "0.01305000000000000000000";
    struct Landing {
        rate: &'static str,
        bills: [[&'static str; 2]; 3],
        qty: i64,
        wire_cost: &'static str,
        stored_cost: &'static str,
    }
    let cases = [
        Landing {
            rate: "1",
            bills: [[NEAR_TIE, "USD"], [SMALL, "ZAR"], ["0.2045", "ZAR"]],
            qty: 100,
            wire_cost: TIE,
            stored_cost: "0.0131",
        },
        Landing {
            rate: "1",
            bills: [[NEAR_TIE, "ZAR"], [SMALL, "ZAR"], ["0.2045", "ZAR"]],
            qty: 100,
            wire_cost: "0.01304999999999999999999999999",
            stored_cost: "0.0130",
        },
        Landing {
            rate: "1",
            bills: [[SMALL, "ZAR"], [NEAR_TIE, "USD"], ["0.2045", "ZAR"]],
            qty: 100,
            wire_cost: TIE,
            stored_cost: "0.0131",
        },
        Landing {
            rate: "1",
            bills: [[SMALL, "ZAR"], ["0.2045", "ZAR"], [NEAR_TIE, "USD"]],
            qty: 100,
            wire_cost: TIE,
            stored_cost: "0.0131",
        },
        Landing {
            rate: "2",
            bills: [
                ["0.5002499999999999999999999994", "USD"],
                [SMALL, "ZAR"],
                ["0.2045", "ZAR"],
            ],
            qty: 100,
            wire_cost: TIE,
            stored_cost: "0.0131",
        },
        Landing {
            rate: "1e-28",
            bills: [["0.01", "USD"]; 3],
            qty: 1,
            wire_cost: "3E-30",
            stored_cost: "0.0000",
        },
    ];
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_supplier(&owner, "Wide landing FX supplier").await;
    let location = app.location_id(&owner, "Kramerville").await;
    for (index, case) in cases.into_iter().enumerate() {
        let item = sku(&format!("LAND-WIDE-FX-{index}")).create(&owner).await;
        let order = raise_order(
            &owner,
            &supplier,
            json!([order_line(&item, case.qty, "1.0000")]),
        )
        .await;
        ship_order(&owner, &order).await;
        let [
            [factory, factory_currency],
            [freight, freight_currency],
            [clearance, clearance_currency],
        ] = case.bills;
        let form = landing_form(
            case.rate,
            ["WIDE-FX-FACTORY", factory, factory_currency],
            ["WIDE-FX-FREIGHT", freight, freight_currency],
            ["WIDE-FX-CLEARANCE", clearance, clearance_currency],
        );
        let landed = land_order(&owner, &order, &form).await.expect(200);
        let fresh = owner.get(&order_path(&order)).await.expect(200);
        let line = &fresh["lines"][0];
        assert_eq!(
            line["unit_cost_zar"], case.stored_cost,
            "fresh GET case {index}"
        );
        assert_eq!(
            landed["lines"][0]["unit_cost_zar"], case.wire_cost,
            "POST case {index}"
        );
        assert_eq!(list(&fresh["bills"]).len(), 3);
        assert_linked_cost_audit(&app, &order, line, "land", case.stored_cost);
        receive_order(&owner, &order, &location).await.expect(200);
        let stock = inventory_row(&owner, text(&item["id"])).await;
        assert_eq!(stock["on_order"].as_f64(), Some(0.0));
        let location_stock = row(&stock["locations"], "location_id", &location);
        assert_eq!(location_stock["on_hand"].as_f64(), Some(case.qty as f64));
        assert_eq!(location_stock["unit_cost_zar"], case.stored_cost);
        assert_linked_cost_audit(&app, &order, line, "receive", case.stored_cost);
    }
}

#[actix_web::test]
async fn landing_fx_uses_the_wider_of_line_total_and_factory_bill_for_approval() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let buyer = app.staff("buyer-wide-land@example.com", "buyer").await;
    let supplier = create_supplier(&owner, "Wide landing cap supplier").await;
    owner
        .patch(
            "/api/v1/settings",
            json!({"po_approval_threshold_zar":"100.00"}),
        )
        .await
        .expect(200);
    for (index, (price, factory, status)) in [
        ("40", "49.995", 200),
        ("40", "50", 200),
        ("40", "50.005", 409),
        ("49.995", "40", 200),
        ("50", "40", 200),
        ("50.005", "40", 409),
    ]
    .into_iter()
    .enumerate()
    {
        let item = sku(&format!("LAND-FX-CAP-{index}")).create(&owner).await;
        let order = raise_order(&owner, &supplier, json!([order_line(&item, 1, price)])).await;
        ship_order(&owner, &order).await;
        let form = landing_form(
            "2",
            ["FX-CAP-FACTORY", factory, "USD"],
            ["FX-CAP-FREIGHT", "0.01", "ZAR"],
            ["FX-CAP-CLEARANCE", "0.01", "ZAR"],
        );
        let result = land_order(&buyer, &order, &form).await.expect(status);
        if status == 409 {
            assert_eq!(
                result,
                json!({"detail":"Purchase order total exceeds approval threshold (100.00 ZAR)"})
            );
            let fresh = owner.get(&order_path(&order)).await.expect(200);
            assert_eq!(fresh["status"], "on_water");
            assert_eq!(fresh["bills"], json!([]));
            assert_eq!(fresh["lines"][0]["unit_cost_zar"], Value::Null);
        }
    }

    let item = sku("LAND-FX-CAP-OVERFLOW").create(&owner).await;
    let order = raise_order(
        &owner,
        &supplier,
        json!([order_line(&item, 999_999_999, "99999999999999.9999")]),
    )
    .await;
    ship_order(&owner, &order).await;
    let form = landing_form(
        "999999999999.999999",
        ["FX-CAP-FACTORY", "1", "USD"],
        ["FX-CAP-FREIGHT", "0.01", "ZAR"],
        ["FX-CAP-CLEARANCE", "0.01", "ZAR"],
    );
    land_order(&buyer, &order, &form).await.expect(409);
    let landed = land_order(&owner, &order, &form).await.expect(200);
    assert_eq!(
        landed["lines"][0]["unit_cost_zar"],
        "1000.000001000020000000020000"
    );
    let fresh = owner.get(&order_path(&order)).await.expect(200);
    let line = &fresh["lines"][0];
    assert_eq!(line["unit_cost_zar"], "1000.0000");
    assert_linked_cost_audit(&app, &order, line, "land", "1000.0000");
    let location = app.location_id(&owner, "Kramerville").await;
    receive_order(&owner, &order, &location).await.expect(200);
    let stock = inventory_row(&owner, text(&item["id"])).await;
    let location_stock = row(&stock["locations"], "location_id", &location);
    assert_eq!(location_stock["on_hand"].as_f64(), Some(999_999_999.0));
    assert_eq!(location_stock["unit_cost_zar"], "1000.0000");
    assert_linked_cost_audit(&app, &order, line, "receive", "1000.0000");
}

#[actix_web::test]
async fn landing_fx_rolls_back_if_a_later_cost_cannot_fit_the_column() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_supplier(&owner, "Landing column-width supplier").await;
    let first = sku("LAND-FX-COLUMN-FIRST").create(&owner).await;
    let second = sku("LAND-FX-COLUMN-SECOND").create(&owner).await;
    let order = raise_order(
        &owner,
        &supplier,
        json!([
            order_line(&first, 1, "0.0001"),
            order_line(&second, 1, "1.0000")
        ]),
    )
    .await;
    let path = order_path(&order);
    for (item, sequence) in [(first, "0"), (second, "1")] {
        assert_eq!(app.sql(
            "UPDATE po_lines SET created_at = timestamp '2026-01-01' + $3::int * interval '1 second'
             WHERE po_id = $1::uuid AND sku_id = $2::uuid",
            &[text(&order["id"]), text(&item["id"]), sequence]), 1);
    }
    ship_order(&owner, &order).await;
    let form = landing_form(
        "1",
        ["WIDTH-FACTORY", "99999999999999.9999", "USD"],
        ["WIDTH-FREIGHT", "10000000000.00", "ZAR"],
        ["WIDTH-CLEARANCE", "0.01", "ZAR"],
    );
    let response = land_order(&owner, &order, &form).await;
    assert_eq!(response.status(), 500, "{}", response.text());
    let fresh = owner.get(&path).await.expect(200);
    assert_eq!(fresh["status"], "on_water");
    assert_eq!(fresh["fx_to_zar"], Value::Null);
    assert_eq!(fresh["bills"], json!([]));
    assert!(
        list(&fresh["lines"])
            .iter()
            .all(|line| line["unit_cost_zar"].is_null())
    );
    assert!(
        app.rows(
            "SELECT id FROM unit_cost_audit WHERE po_id = $1::uuid",
            &[text(&order["id"])]
        )
        .is_empty()
    );
}
#[actix_web::test]
async fn landing_fx_reply_preserves_the_bill_amount_exponents() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_supplier(&owner, "Bill exponent supplier").await;
    for (index, (amount, expected)) in [("1e6", "3E+6"), ("1000000", "3.00E+6")]
        .into_iter()
        .enumerate()
    {
        let item = sku(&format!("LAND-BILL-EXP-{index}")).create(&owner).await;
        let order = raise_order(&owner, &supplier, json!([order_line(&item, 1, "1.0000")])).await;
        ship_order(&owner, &order).await;
        let form = landing_form(
            "1",
            ["EXP-FACTORY", amount, "ZAR"],
            ["EXP-FREIGHT", amount, "ZAR"],
            ["EXP-CLEARANCE", amount, "ZAR"],
        );
        let landed = land_order(&owner, &order, &form).await.expect(200);
        let fresh = owner.get(&order_path(&order)).await.expect(200);
        let line = &fresh["lines"][0];
        assert_eq!(landed["lines"][0]["unit_cost_zar"], expected, "{amount}");
        assert_eq!(line["unit_cost_zar"], "3000000.0000");
        let cost = "/lines/0/unit_cost_zar";
        record_response_decimal("post", LAND_PURCHASE_ORDER_ROUTE, 200, cost, &landed);
        record_response_decimal("get", PURCHASE_ORDER_ROUTE, 200, cost, &fresh);
        for bill in list(&fresh["bills"]) {
            assert_eq!(bill["amount"], "1000000.0000");
        }
        assert_linked_cost_audit(&app, &order, line, "land", "3000000.0000");
    }
}

/// Give the legacy relationship both physical scan orders in an isolated database.
/// Rust uses the distinct timestamps directly.
fn use_fixture_line_order(app: &TestApp) {
    let database = app.value(
        "SELECT to_jsonb(quote_ident(current_database())) AS value",
        &[],
    );
    for (setting, value) in [
        ("enable_indexscan", "off"),
        ("enable_indexonlyscan", "off"),
        ("enable_bitmapscan", "off"),
        ("max_parallel_workers_per_gather", "0"),
    ] {
        app.sql(
            &format!("ALTER DATABASE {} SET {setting} = {value}", text(&database)),
            &[],
        );
    }
    app.sql(
        "CREATE INDEX landing_sequence_fixture ON po_lines (created_at, id)",
        &[],
    );
}

async fn ship_in_fixture_order(
    app: &TestApp,
    owner: &Client,
    supplier: &str,
    lines: &[Value],
    expected_groups: &str,
) -> Value {
    let order = raise_order(owner, supplier, json!(lines)).await;
    for (sequence, line) in lines.iter().enumerate() {
        assert_eq!(
            app.sql(
                "UPDATE po_lines
                 SET created_at = timestamp '2026-01-01' + $3::int * interval '1 second'
                 WHERE po_id = $1::uuid AND sku_id = $2::uuid",
                &[
                    text(&order["id"]),
                    text(&line["sku_id"]),
                    &sequence.to_string()
                ],
            ),
            1
        );
    }
    app.sql("CLUSTER po_lines USING landing_sequence_fixture", &[]);
    let shipped = ship_order(owner, &order).await;
    let groups = list(&shipped["lines"])
        .iter()
        .map(|line| {
            if line["qty"].as_f64() == Some(1.0) {
                's'
            } else {
                'L'
            }
        })
        .collect::<String>();
    assert_eq!(groups, expected_groups);
    shipped
}

async fn landing_sequence_lines(
    owner: &Client,
    prefix: &str,
    count: usize,
    qty: i64,
    price: &str,
) -> Vec<Value> {
    let mut lines = Vec::new();
    for index in 0..count {
        let item = sku(&format!("{prefix}-{index}")).create(owner).await;
        lines.push(order_line(&item, qty, price));
    }
    lines
}

#[actix_web::test]
async fn landing_approval_cannot_change_with_line_order() {
    let legacy = std::env::var_os("FO_BRIDGE").is_some();
    for small_first in [true, false] {
        let app = TestApp::new().await;
        use_fixture_line_order(&app);
        let owner = app.owner().await;
        let buyer = app.staff("landing-order-buyer@example.com", "buyer").await;
        let identity = buyer.get("/api/v1/auth/me").await.expect(200);
        assert!(list(&identity["permissions"]).contains(&json!("catalogue.mutate")));
        assert!(!list(&identity["permissions"]).contains(&json!("users.manage")));
        let supplier = create_supplier(&owner, "Stable landing approval supplier").await;
        let big = landing_sequence_lines(
            &owner,
            "LAND-CAP-BIG",
            20,
            1_000_000_000,
            "50000000000000.0000",
        )
        .await;
        let small = landing_sequence_lines(&owner, "LAND-CAP-SMALL", 30, 1, "0.0004").await;
        let lines = if small_first {
            [small, big.clone()].concat()
        } else {
            [big.clone(), small].concat()
        };
        let groups = if small_first {
            format!("{}{}", "s".repeat(30), "L".repeat(20))
        } else {
            format!("{}{}", "L".repeat(20), "s".repeat(30))
        };
        let order = ship_in_fixture_order(&app, &owner, &supplier, &lines, &groups).await;
        owner
            .patch(
                "/api/v1/settings",
                json!({"po_approval_threshold_zar":"100.00"}),
            )
            .await
            .expect(200);
        let form = landing_form(
            "1e-22",
            ["SEQ-CAP-FACTORY", "1", "USD"],
            ["SEQ-CAP-FREIGHT", "0.01", "ZAR"],
            ["SEQ-CAP-CLEARANCE", "0.01", "ZAR"],
        );
        let decision = land_order(&buyer, &order, &form).await;
        let buyer_status = decision.status();
        let reply = if buyer_status == 409 {
            assert_eq!(
                decision.json(),
                json!({"detail":"Purchase order total exceeds approval threshold (100.00 ZAR)"})
            );
            let refused = owner.get(&order_path(&order)).await.expect(200);
            assert_eq!(refused["status"], "on_water");
            assert_eq!(refused["fx_to_zar"], Value::Null);
            assert_eq!(refused["bills"], json!([]));
            assert!(
                list(&refused["lines"])
                    .iter()
                    .all(|line| line["unit_cost_zar"].is_null())
            );
            assert!(
                app.rows(
                    "SELECT id FROM unit_cost_audit WHERE po_id = $1::uuid",
                    &[text(&order["id"])]
                )
                .is_empty()
            );
            land_order(&owner, &order, &form).await.expect(200)
        } else {
            decision.expect(200)
        };
        let read = owner.get(&order_path(&order)).await.expect(200);
        assert_eq!(read["status"], "landed");
        assert_eq!(read["fx_to_zar"], "0.000000");
        assert_eq!(list(&read["bills"]).len(), 3);
        assert_eq!(list(&read["lines"]).len(), 50);
        for line in list(&read["lines"]) {
            assert_eq!(line["unit_cost_zar"], "0.0000");
            assert_linked_cost_audit(&app, &order, line, "land", "0.0000");
        }
        let representative = row(&reply["lines"], "sku_id", text(&big[0]["sku_id"]));
        eprintln!(
            "cap fixture small_first={small_first} buyer={buyer_status} large_line_post={} stored={}",
            representative["unit_cost_zar"],
            row(&read["lines"], "id", text(&representative["id"]))["unit_cost_zar"],
        );
        let expected = if legacy && !small_first { 200 } else { 409 };
        assert_eq!(buyer_status, expected, "small_first={small_first}");
        let wire = if legacy && !small_first {
            "1.000000000000000000005E-12"
        } else {
            "1.000000000000000000004999988E-12"
        };
        assert_eq!(representative["unit_cost_zar"], wire);

        let equality = ship_in_fixture_order(&app, &owner, &supplier, &big, &"L".repeat(20)).await;
        land_order(&buyer, &equality, &form).await.expect(200);
        let read = owner.get(&order_path(&equality)).await.expect(200);
        assert_eq!(read["status"], "landed");
        assert_eq!(read["lines"][0]["unit_cost_zar"], "0.0000");
    }
}

#[actix_web::test]
async fn landing_stores_the_same_cost_when_line_order_is_reversed() {
    let legacy = std::env::var_os("FO_BRIDGE").is_some();
    for small_first in [true, false] {
        let app = TestApp::new().await;
        use_fixture_line_order(&app);
        let owner = app.owner().await;
        let supplier = create_supplier(&owner, "Stable allocation supplier").await;
        let big = landing_sequence_lines(
            &owner,
            "LAND-COST-BIG",
            11,
            999_999_999,
            "99999999999999.9999",
        )
        .await;
        let small = landing_sequence_lines(&owner, "LAND-COST-SMALL", 30, 1, "0.0004").await;
        let lines = if small_first {
            [small, big.clone()].concat()
        } else {
            [big.clone(), small].concat()
        };
        let groups = if small_first {
            format!("{}{}", "s".repeat(30), "L".repeat(11))
        } else {
            format!("{}{}", "L".repeat(11), "s".repeat(30))
        };
        let order = ship_in_fixture_order(&app, &owner, &supplier, &lines, &groups).await;
        let form = landing_form(
            "1",
            ["SEQ-COST-FACTORY", "110549998", "ZAR"],
            ["SEQ-COST-FREIGHT", "0.8894500000000000002", "ZAR"],
            ["SEQ-COST-CLEARANCE", "1", "ZAR"],
        );
        let posted = land_order(&owner, &order, &form).await.expect(200);
        let stored = owner.get(&order_path(&order)).await.expect(200);
        let example = row(&stored["lines"], "sku_id", text(&big[0]["sku_id"]));
        let reply = row(&posted["lines"], "id", text(&example["id"]));
        eprintln!(
            "allocation small_first={small_first} POST={} GET={}",
            reply["unit_cost_zar"], example["unit_cost_zar"]
        );

        let (wide, stored_big) = if legacy && !small_first {
            ("0.01005000000000000000000000002", "0.0101")
        } else {
            ("0.01004999999999999999999999991", "0.0100")
        };
        assert_eq!(reply["unit_cost_zar"], wide);
        for line in list(&stored["lines"]) {
            let expected = if line["qty"].as_f64() == Some(1.0) {
                "0.0000"
            } else {
                stored_big
            };
            assert_eq!(line["unit_cost_zar"], expected);
            assert_linked_cost_audit(&app, &order, line, "land", expected);
        }
    }
}

struct WideLandingFormCase {
    fx: &'static str,
    bills: [[&'static str; 2]; 3],
    reply_cost: &'static str,
    stored_cost: &'static str,
    stored_fx: &'static str,
    stored_factory: &'static str,
}

async fn check_wide_landing_form(case: WideLandingFormCase) {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_supplier(&owner, "Wide multipart supplier").await;
    let item = sku("LAND-FORM-WIDE").create(&owner).await;
    let order = raise_order(&owner, &supplier, json!([order_line(&item, 1, "1.0000")])).await;
    ship_order(&owner, &order).await;
    let [
        [factory, factory_currency],
        [freight, freight_currency],
        [clearance, clearance_currency],
    ] = case.bills;
    let form = landing_form(
        case.fx,
        ["WIDTH-FORM-FACTORY", factory, factory_currency],
        ["WIDTH-FORM-FREIGHT", freight, freight_currency],
        ["WIDTH-FORM-CLEARANCE", clearance, clearance_currency],
    );
    let reply = land_order(&owner, &order, &form).await.expect(200);
    assert_eq!(reply["fx_to_zar"], case.fx.replace('e', "E"));
    assert_eq!(reply["lines"][0]["unit_cost_zar"], case.reply_cost);
    let read = owner.get(&order_path(&order)).await.expect(200);
    assert_eq!(read["fx_to_zar"], case.stored_fx);
    assert_eq!(read["lines"][0]["unit_cost_zar"], case.stored_cost);
    assert_eq!(
        row(&read["bills"], "invoice_number", "WIDTH-FORM-FACTORY")["amount"],
        case.stored_factory,
    );
    for pointer in ["/fx_to_zar", "/lines/0/unit_cost_zar"] {
        record_response_decimal("post", LAND_PURCHASE_ORDER_ROUTE, 200, pointer, &reply);
        record_response_decimal("get", PURCHASE_ORDER_ROUTE, 200, pointer, &read);
    }
    assert_linked_cost_audit(&app, &order, &read["lines"][0], "land", case.stored_cost);
    let location = app.location_id(&owner, "Kramerville").await;
    receive_order(&owner, &order, &location).await.expect(200);
    let stock = inventory_row(&owner, text(&item["id"])).await;
    let location_stock = row(&stock["locations"], "location_id", &location);
    assert_eq!(location_stock["on_hand"].as_f64(), Some(1.0));
    assert_eq!(location_stock["unit_cost_zar"], case.stored_cost);
    assert_linked_cost_audit(&app, &order, &read["lines"][0], "receive", case.stored_cost);
}

async fn check_tiny_landing_fx(fx: &'static str, reply_cost: &'static str) {
    check_wide_landing_form(WideLandingFormCase {
        fx,
        bills: [["0.01", "USD"]; 3],
        reply_cost,
        stored_cost: "0.0000",
        stored_fx: "0.000000",
        stored_factory: "0.0100",
    })
    .await;
}

#[actix_web::test]
async fn landing_accepts_positive_multipart_fx_below_the_fixed_decimal_scale() {
    check_tiny_landing_fx("1e-29", "3E-31").await;
}

#[actix_web::test]
async fn landing_accepts_a_wide_factory_bill_coefficient() {
    check_wide_landing_form(WideLandingFormCase {
        fx: "1",
        bills: [
            ["1.00049999999999999999999999901", "USD"],
            ["0.01", "ZAR"],
            ["0.01", "ZAR"],
        ],
        reply_cost: "1.020499999999999999999999999",
        stored_cost: "1.0205",
        stored_fx: "1.000000",
        stored_factory: "1.0005",
    })
    .await;
}

#[actix_web::test]
async fn landing_rounds_a_wide_multipart_fx_at_the_context_and_storage_boundaries() {
    check_wide_landing_form(WideLandingFormCase {
        fx: "1.00004999999999999999999999999",
        bills: [["1", "USD"], ["0.01", "ZAR"], ["0.01", "ZAR"]],
        reply_cost: "1.02005000000000000000000",
        stored_cost: "1.0201",
        stored_fx: "1.000050",
        stored_factory: "1.0000",
    })
    .await;
}

/// Try landing as the buyer, checking the complete durable state if denied.
async fn landing_as_buyer_or_retry_as_owner(
    app: &TestApp,
    owner: &Client,
    buyer: &Client,
    order: &Value,
    form: &[(&str, &str)],
    threshold: &str,
) -> (u16, Value) {
    let path = order_path(order);
    let before = owner.get(&path).await.expect(200);
    assert_eq!(before["status"], "on_water");
    let mut stocks = Vec::new();
    for line in list(&before["lines"]) {
        let sku_id = text(&line["sku_id"]);
        stocks.push((sku_id, inventory_row(owner, sku_id).await));
    }
    let storage = app.fakes().storage.calls();
    let result = land_order(buyer, order, form).await;
    if result.status() != 409 {
        return (result.status(), result.expect(200));
    }
    assert_eq!(
        result.expect(409),
        json!({"detail":format!("Purchase order total exceeds approval threshold ({threshold} ZAR)")}),
    );
    assert_eq!(app.fakes().storage.calls(), storage);
    assert_eq!(owner.get(&path).await.expect(200), before);
    assert!(
        app.rows(
            "SELECT id FROM unit_cost_audit WHERE po_id = $1::uuid",
            &[text(&order["id"])]
        )
        .is_empty()
    );
    for (sku_id, stock) in stocks {
        assert_eq!(inventory_row(owner, sku_id).await, stock);
    }
    (409, land_order(owner, order, form).await.expect(200))
}

async fn assert_landing_first_receipt(
    app: &TestApp,
    owner: &Client,
    order: &Value,
    landed: &Value,
    expected_store: &str,
    expected_wire: Option<&str>,
) {
    let read = owner.get(&order_path(order)).await.expect(200);
    assert_eq!(read["status"], "landed");
    assert_eq!(list(&read["bills"]).len(), 3);
    assert_eq!(list(&read["lines"]).len(), list(&landed["lines"]).len());
    for line in list(&read["lines"]) {
        let wire = row(&landed["lines"], "id", text(&line["id"]));
        if let Some(expected_wire) = expected_wire {
            assert_eq!(wire["unit_cost_zar"], expected_wire);
        }
        assert_eq!(line["unit_cost_zar"], expected_store);
        assert_linked_cost_audit(app, order, line, "land", expected_store);
        let stock = inventory_row(owner, text(&line["sku_id"])).await;
        assert_eq!(stock["on_hand"].as_f64(), Some(0.0));
        assert_eq!(stock["on_order"].as_f64(), line["qty"].as_f64());
    }
    let location = app.location_id(owner, "Kramerville").await;
    let received = receive_order(owner, order, &location).await.expect(200);
    assert_eq!(received["status"], "received");
    for line in list(&read["lines"]) {
        let stock = inventory_row(owner, text(&line["sku_id"])).await;
        let destination = row(&stock["locations"], "location_id", &location);
        assert_eq!(stock["on_order"].as_f64(), Some(0.0));
        assert_eq!(destination["on_hand"].as_f64(), line["qty"].as_f64());
        assert_eq!(destination["unit_cost_zar"], expected_store);
        assert_linked_cost_audit(app, order, line, "receive", expected_store);
    }
    let fresh = owner.get(&order_path(order)).await.expect(200);
    assert_eq!(fresh["status"], "received");
}

#[actix_web::test]
async fn landing_uses_exact_subtotal_for_approval_in_both_orders() {
    let legacy = std::env::var_os("FO_BRIDGE").is_some();
    let mut decisions = Vec::new();
    for reversed in [false, true] {
        let app = TestApp::new().await;
        use_fixture_line_order(&app);
        let owner = app.owner().await;
        let buyer = app
            .staff("landing-policy-probe-buyer@example.com", "buyer")
            .await;
        let identity = buyer.get("/api/v1/auth/me").await.expect(200);
        assert!(list(&identity["permissions"]).contains(&json!("catalogue.mutate")));
        assert!(!list(&identity["permissions"]).contains(&json!("users.manage")));
        let supplier = create_supplier(&owner, "Landing policy precise threshold supplier").await;
        let mut lines = landing_sequence_lines(
            &owner,
            "CAP-200-LARGE",
            19,
            2_000_000_000,
            "50000000000000.0000",
        )
        .await;
        lines.extend(
            landing_sequence_lines(
                &owner,
                "CAP-200-LARGE-ADJUSTED",
                1,
                2_000_000_000,
                "49999999999999.5000",
            )
            .await,
        );
        let mut equality = lines.clone();
        equality[19]["factory_unit_amount"] = json!("50000000000000.0000");
        lines.extend(landing_sequence_lines(&owner, "CAP-200-NEAR", 1, 1, "999999999.9991").await);
        lines.extend(landing_sequence_lines(&owner, "CAP-200-TINY", 2, 1, "0.0006").await);
        if reversed {
            lines.reverse();
        }
        let groups = if reversed {
            format!("sss{}", "L".repeat(20))
        } else {
            format!("{}sss", "L".repeat(20))
        };
        let report_order = ship_in_fixture_order(&app, &owner, &supplier, &lines, &groups).await;
        let form = landing_form(
            "1e-22",
            ["PROBE-CAP-FACTORY", "1", "USD"],
            ["PROBE-CAP-FREIGHT", "0.01", "ZAR"],
            ["PROBE-CAP-CLEARANCE", "0.01", "ZAR"],
        );
        let sku_id = text(&equality[0]["sku_id"]);
        owner
            .patch(
                "/api/v1/settings",
                json!({"po_approval_threshold_zar":"200.00"}),
            )
            .await
            .expect(200);
        let (decision, landed) = landing_as_buyer_or_retry_as_owner(
            &app,
            &owner,
            &buyer,
            &report_order,
            &form,
            "200.00",
        )
        .await;
        decisions.push(decision);
        let wire = row(&landed["lines"], "sku_id", sku_id);
        eprintln!(
            "cap 200.00 reversed={reversed} buyer={decision} immediate_cost={} stored=0.0000",
            wire["unit_cost_zar"],
        );
        assert_landing_first_receipt(&app, &owner, &report_order, &landed, "0.0000", None).await;

        let equality =
            ship_in_fixture_order(&app, &owner, &supplier, &equality, &"L".repeat(20)).await;
        land_order(&buyer, &equality, &form).await.expect(200);
        let read = owner.get(&order_path(&equality)).await.expect(200);
        assert_eq!(read["status"], "landed");
        assert_eq!(read["lines"][0]["unit_cost_zar"], "0.0000");
        eprintln!("genuine equality at 200.00 reversed={reversed} buyer=200");
    }
    let expected = if legacy { [409, 200] } else { [409, 409] };
    assert_eq!(decisions, expected, "large-first followed by small-first");
}

#[actix_web::test]
async fn landing_allocates_eight_equal_lines_with_one_subtotal_round() {
    let legacy = std::env::var_os("FO_BRIDGE").is_some();
    for reversed in [false, true] {
        let app = TestApp::new().await;
        use_fixture_line_order(&app);
        let owner = app.owner().await;
        let supplier = create_supplier(&owner, "Landing policy equal weights supplier").await;
        let mut lines = landing_sequence_lines(
            &owner,
            "POLICY-COST",
            8,
            2_222_222_222,
            "99999999999999.9998",
        )
        .await;
        if reversed {
            lines.reverse();
        }
        let order = ship_in_fixture_order(&app, &owner, &supplier, &lines, "LLLLLLLL").await;
        let seen: Vec<_> = list(&order["lines"])
            .iter()
            .map(|line| text(&line["sku_id"]))
            .collect();
        let wanted: Vec<_> = lines.iter().map(|line| text(&line["sku_id"])).collect();
        assert_eq!(seen, wanted);
        let form = landing_form(
            "1",
            ["POLICY-COST-FACTORY", "178666664.6488", "ZAR"],
            ["POLICY-COST-FREIGHT", "1", "ZAR"],
            ["POLICY-COST-CLEARANCE", "1", "ZAR"],
        );
        let landed = land_order(&owner, &order, &form).await.expect(200);
        let (wire, stored) = if legacy {
            ("0.01004999999999999999999999999", "0.0100")
        } else {
            ("0.0100500000000000", "0.0101")
        };
        assert_landing_first_receipt(&app, &owner, &order, &landed, stored, Some(wire)).await;
        eprintln!(
            "eight equal weights reversed={reversed} POST={wire} GET={stored} LAND={stored} RECEIVE={stored}"
        );
    }
}

#[actix_web::test]
async fn landing_uses_exact_converted_factory_bill_when_it_exceeds_line_subtotal() {
    let legacy = std::env::var_os("FO_BRIDGE").is_some();
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let buyer = app
        .staff("landing-bill-approval-buyer@example.com", "buyer")
        .await;
    let supplier = create_supplier(&owner, "Landing approval factory bill supplier").await;
    let mut decisions = Vec::new();
    for (index, (cap, fx, amount, stored)) in [
        ("200.00", "2", "99.99999999999999999999999999", "200.0200"),
        ("200.00", "2", "100", "200.0200"),
        ("200.00", "2", "100.00000000000000000000000001", "200.0200"),
        ("100.00", "1", "100", "100.0200"),
        ("100.00", "1", "100.000000000000000000000000001", "100.0200"),
    ]
    .into_iter()
    .enumerate()
    {
        owner
            .patch("/api/v1/settings", json!({"po_approval_threshold_zar":cap}))
            .await
            .expect(200);
        let item = sku(&format!("EXACT-BILL-{index}")).create(&owner).await;
        let order = raise_order(&owner, &supplier, json!([order_line(&item, 1, "1.0000")])).await;
        ship_order(&owner, &order).await;
        let form = landing_form(
            fx,
            ["APPROVAL-FACTORY", amount, "USD"],
            ["APPROVAL-FREIGHT", "0.01", "ZAR"],
            ["APPROVAL-CLEARANCE", "0.01", "ZAR"],
        );
        let (decision, landed) =
            landing_as_buyer_or_retry_as_owner(&app, &owner, &buyer, &order, &form, cap).await;
        decisions.push(decision);
        eprintln!(
            "factory bill {amount} FX {fx} cap={cap} buyer={decision} POST={} GET/LAND/RECEIVE={stored}",
            landed["lines"][0]["unit_cost_zar"]
        );
        assert_landing_first_receipt(&app, &owner, &order, &landed, stored, None).await;
    }
    let expected = if legacy {
        [200, 200, 200, 200, 200]
    } else {
        [200, 200, 409, 200, 409]
    };
    assert_eq!(decisions, expected, "below, equal, and above exact cap");
}

#[actix_web::test]
async fn landing_multipart_accepts_fx_beyond_eighty_four_places() {
    check_tiny_landing_fx("1e-85", "3E-87").await;
}

#[actix_web::test]
async fn landing_multipart_keeps_an_fx_tail_past_eighty_four_places() {
    check_wide_landing_form(WideLandingFormCase {
        fx: "1.0000500000000000000000000000000000000000000000000000000000000000000000000000000000001",
        bills: [["1", "USD"], ["0.01", "ZAR"], ["0.01", "ZAR"]],
        reply_cost: "1.02005000000000000000000",
        stored_cost: "1.0201",
        stored_fx: "1.000050",
        stored_factory: "1.0000",
    })
    .await;
}

#[actix_web::test]
async fn landing_multipart_keeps_plain_and_padded_fx_reply_costs_distinct() {
    check_tiny_landing_fx("1e-84", "3E-86").await;
    check_tiny_landing_fx("1.000000e-84", "3.00E-86").await;
}

#[actix_web::test]
async fn landing_multipart_accepts_the_postgresql_numeric_scale_boundary() {
    // ZAR bills isolate the submitted FX from the computed cost's NUMERIC scale.
    for fx in ["1e-16383", "1.000000e-16377"] {
        check_wide_landing_form(WideLandingFormCase {
            fx,
            bills: [["0.01", "ZAR"]; 3],
            reply_cost: "0.03",
            stored_cost: "0.0300",
            stored_fx: "0.000000",
            stored_factory: "0.0100",
        })
        .await;
    }
    // USD conversion moves this rate two places further, to the cost parameter limit.
    check_tiny_landing_fx("1e-16381", "3E-16383").await;
}

#[actix_web::test]
async fn landing_multipart_excessive_scale_leaves_the_order_available_to_retry() {
    let legacy = std::env::var_os("FO_BRIDGE").is_some();
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_supplier(&owner, "Landing multipart scale boundary supplier").await;
    let sku = sku("LAND-FORM-SCALE-LIMIT").create(&owner).await;
    let order = raise_order(&owner, &supplier, json!([order_line(&sku, 1, "1.0000")])).await;
    ship_order(&owner, &order).await;
    let path = order_path(&order);
    let before = owner.get(&path).await.expect(200);
    let storage = app.fakes().storage.calls();
    let stock = inventory_row(&owner, text(&sku["id"])).await;
    let bills = [
        ["LIMIT-FACTORY", "0.01", "ZAR"],
        ["LIMIT-FREIGHT", "0.01", "ZAR"],
        ["LIMIT-CLEARANCE", "0.01", "ZAR"],
    ];
    let fx = "1e-16384";
    let refused = land_order(
        &owner,
        &order,
        &landing_form(fx, bills[0], bills[1], bills[2]),
    )
    .await;
    if legacy {
        assert_eq!(refused.status(), 500, "{}", refused.text());
    } else {
        assert_eq!(
            refused.expect(422),
            json!({"detail":[{
                "type":"decimal_parsing", "loc":["body","fx_to_zar"],
                "msg":"Input should be a valid decimal", "input":fx,
            }]})
        );
    }
    assert_eq!(owner.get(&path).await.expect(200), before);
    assert_eq!(inventory_row(&owner, text(&sku["id"])).await, stock);
    assert_eq!(app.fakes().storage.calls(), storage);
    assert!(
        app.rows(
            "SELECT id FROM unit_cost_audit WHERE po_id = $1::uuid",
            &[text(&order["id"])]
        )
        .is_empty()
    );

    let landed = land_order(
        &owner,
        &order,
        &landing_form("1", bills[0], bills[1], bills[2]),
    )
    .await
    .expect(200);
    assert_landing_first_receipt(&app, &owner, &order, &landed, "0.0300", Some("0.03")).await;
}

const BILL_KINDS: [&str; 3] = ["factory", "freight", "clearance"];

fn landing_pdf_paths(app: &TestApp, order: &Value) -> BTreeSet<PathBuf> {
    let directory = app
        .fakes()
        .storage
        .folder()
        .join("tenants")
        .join(app.team_id().to_string())
        .join("landing-bills")
        .join(text(&order["id"]));
    let entries = match fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return BTreeSet::new(),
        Err(error) => panic!("{}: {error}", directory.display()),
    };
    entries
        .map(|entry| {
            let path = entry.unwrap().path();
            assert_eq!(fs::read(&path).unwrap(), MINIMAL_PDF, "{}", path.display());
            fs::canonicalize(path).unwrap()
        })
        .collect()
}

fn linked_landing_pdf_paths(
    app: &TestApp,
    order: &Value,
    persisted_amounts: [&str; 3],
) -> BTreeSet<PathBuf> {
    let bills = app.rows(
        "SELECT kind, currency, amount::text AS amount, pdf_storage_key
         FROM landing_bills WHERE po_id = $1::uuid",
        &[text(&order["id"])],
    );
    assert_eq!(bills.len(), BILL_KINDS.len());
    BILL_KINDS
        .into_iter()
        .zip(persisted_amounts)
        .map(|(kind, amount)| {
            let bill = bills.iter().find(|bill| bill["kind"] == kind).unwrap();
            assert_eq!(bill["amount"], amount, "{kind}");
            let key = fs::canonicalize(text(&bill["pdf_storage_key"])).unwrap();
            let filename = key.file_name().unwrap().to_str().unwrap();
            assert!(filename.starts_with(&format!("{kind}-")), "{filename}");
            assert!(filename.ends_with(".pdf"), "{filename}");
            key
        })
        .collect()
}

async fn assert_failed_landing_is_uncommitted(
    app: &TestApp,
    owner: &Client,
    before: &Value,
    stock: &Value,
) {
    let fresh = owner.get(&order_path(before)).await.expect(200);
    assert_eq!(fresh, *before);
    assert_eq!(fresh["status"], "on_water");
    let sku = text(&fresh["lines"][0]["sku_id"]);
    assert_eq!(inventory_row(owner, sku).await, *stock);
    for query in [
        "SELECT id FROM landing_bills WHERE po_id = $1::uuid",
        "SELECT id FROM unit_cost_audit WHERE po_id = $1::uuid",
        "SELECT id FROM po_lines WHERE po_id = $1::uuid AND unit_cost_zar IS NOT NULL",
    ] {
        assert!(
            app.rows(query, &[text(&before["id"])]).is_empty(),
            "{query}"
        );
    }
}

struct BillStorageCase<'a> {
    position: usize,
    qty: i64,
    unstorable: &'a str,
    corrected: &'a str,
    stored_bill: &'a str,
    reply_cost: &'a str,
    stored_cost: &'a str,
}

async fn check_landing_bill_storage(case: BillStorageCase<'_>) {
    let legacy = std::env::var_os("FO_BRIDGE").is_some();
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_supplier(&owner, "Landing bill projection supplier").await;
    let item = sku("LAND-BILL-PROJECTION").create(&owner).await;
    let order = raise_order(
        &owner,
        &supplier,
        json!([order_line(&item, case.qty, "1.0000")]),
    )
    .await;
    let form = |amount| {
        let mut bills = [
            ["PROJECTION-FACTORY", "0.01", "ZAR"],
            ["PROJECTION-FREIGHT", "0.01", "ZAR"],
            ["PROJECTION-CLEARANCE", "0.01", "ZAR"],
        ];
        bills[case.position][1] = amount;
        landing_form("1", bills[0], bills[1], bills[2])
    };
    let invalid = form(case.unstorable);
    let premature = land_order(&owner, &order, &invalid).await.expect(409);
    assert_eq!(
        premature["detail"],
        "Purchase order must be on water to land"
    );
    assert!(landing_pdf_paths(&app, &order).is_empty());

    ship_order(&owner, &order).await;
    let before = owner.get(&order_path(&order)).await.expect(200);
    let stock = inventory_row(&owner, text(&item["id"])).await;
    let refused = land_order(&owner, &order, &invalid).await;
    assert_eq!(refused.status(), 500, "{}", refused.text());
    assert_eq!(refused.text(), "Internal Server Error");
    assert_failed_landing_is_uncommitted(&app, &owner, &before, &stock).await;
    let unreferenced = landing_pdf_paths(&app, &order);
    let seen: Vec<_> = unreferenced
        .iter()
        .map(|path| path.file_name().unwrap().to_string_lossy())
        .collect();
    eprintln!(
        "{} refused 500, no database writes, unattached PDFs {seen:?}",
        BILL_KINDS[case.position]
    );

    let posted = land_order(&owner, &order, &form(case.corrected))
        .await
        .expect(200);
    let mut amounts = ["0.0100"; 3];
    amounts[case.position] = case.stored_bill;
    let linked = linked_landing_pdf_paths(&app, &order, amounts);
    assert_eq!(linked.len(), 3);
    assert!(unreferenced.is_disjoint(&linked));
    assert_eq!(
        landing_pdf_paths(&app, &order),
        unreferenced
            .union(&linked)
            .cloned()
            .collect::<BTreeSet<_>>(),
    );
    assert_landing_first_receipt(
        &app,
        &owner,
        &order,
        &posted,
        case.stored_cost,
        Some(case.reply_cost),
    )
    .await;
    eprintln!(
        "{} retry bill={} POST cost={} GET/LAND/RECEIVE cost={} linked PDFs={}",
        BILL_KINDS[case.position],
        case.stored_bill,
        case.reply_cost,
        case.stored_cost,
        linked.len(),
    );
    let expected_unreferenced = if legacy { case.position + 1 } else { 0 };
    assert_eq!(unreferenced.len(), expected_unreferenced, "{seen:?}");
}

#[actix_web::test]
async fn landing_bill_storage_rejects_all_positions_that_round_to_zero_before_upload() {
    let just_below_half_quantum = format!("0.00004{}", "9".repeat(80));
    for position in [2, 0, 1] {
        check_landing_bill_storage(BillStorageCase {
            position,
            qty: 1,
            unstorable: &just_below_half_quantum,
            corrected: "0.00005",
            stored_bill: "0.0001",
            reply_cost: "0.02005",
            stored_cost: "0.0201",
        })
        .await;
    }
}

#[actix_web::test]
async fn landing_bill_storage_rejects_upper_carry_before_upload() {
    let just_below_carry = format!("99999999999999.99994{}", "9".repeat(80));
    check_landing_bill_storage(BillStorageCase {
        position: 2,
        qty: 10,
        unstorable: "99999999999999.99995",
        corrected: &just_below_carry,
        stored_bill: "99999999999999.9999",
        reply_cost: "10000000000000.001995000",
        stored_cost: "10000000000000.0020",
    })
    .await;
}

#[actix_web::test]
async fn landing_bill_storage_preserves_wide_positive_cost_through_zero_storage_and_receipt() {
    let legacy = std::env::var_os("FO_BRIDGE").is_some();
    for (index, (fx, wide)) in [("1e-16382", "3E-16384"), ("1e-16383", "3E-16385")]
        .into_iter()
        .enumerate()
    {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let supplier = create_supplier(&owner, "Landing wide derived cost supplier").await;
        let item = sku(&format!("LAND-DERIVED-WIDE-{index}"))
            .create(&owner)
            .await;
        let order = raise_order(&owner, &supplier, json!([order_line(&item, 1, "1.0000")])).await;
        ship_order(&owner, &order).await;
        let before = owner.get(&order_path(&order)).await.expect(200);
        let stock = inventory_row(&owner, text(&item["id"])).await;
        let form = landing_form(
            fx,
            ["DERIVED-FACTORY", "0.01", "USD"],
            ["DERIVED-FREIGHT", "0.01", "USD"],
            ["DERIVED-CLEARANCE", "0.01", "USD"],
        );
        let landed = land_order(&owner, &order, &form).await;
        if legacy {
            assert_eq!(landed.status(), 500, "{}", landed.text());
            assert_failed_landing_is_uncommitted(&app, &owner, &before, &stock).await;
            assert!(landing_pdf_paths(&app, &order).is_empty());
            eprintln!("FX {fx} legacy 500 binding cost {wide}, no persisted state or PDFs");
        } else {
            let posted = landed.expect(200);
            assert_eq!(posted["fx_to_zar"], fx.replace('e', "E"));
            let fresh = owner.get(&order_path(&order)).await.expect(200);
            assert_eq!(fresh["fx_to_zar"], "0.000000");
            let linked = linked_landing_pdf_paths(&app, &order, ["0.0100"; 3]);
            assert_eq!(linked.len(), 3);
            assert_eq!(landing_pdf_paths(&app, &order), linked);
            assert_landing_first_receipt(&app, &owner, &order, &posted, "0.0000", Some(wide)).await;
            eprintln!(
                "FX {fx} native POST cost {wide}, GET/LAND/RECEIVE 0.0000, three linked PDFs"
            );
        }
    }
}
