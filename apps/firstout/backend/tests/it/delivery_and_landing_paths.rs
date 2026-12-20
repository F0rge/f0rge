//! Characterisation tests: delivery line text, and how landing bills are checked and stored.

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use actix_web::http::Method;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, Response, TestApp,
    factories::{
        customers::create_customer,
        laybys::layby_payload,
        ledger::post_empty,
        orders::open_held_order,
        purchase_orders::{landing_form, order_line, order_path, raise_order, ship_order},
        purchasing::{MINIMAL_PDF, create_supplier, receive},
        skus::{set_retail_price, sku},
        values::{dec, text},
    },
};

const KINDS: [&str; 3] = ["factory", "freight", "clearance"];
const INVOICE_NUMBERS: [&str; 3] = ["FAC-9", "FRE-9", "CLR-9"];
const AMOUNTS: [&str; 3] = ["1000.00", "500.00", "200.00"];

/// A PDF of its own for each kind of bill.
fn pdfs() -> [Vec<u8>; 3] {
    KINDS.map(|kind| [MINIMAL_PDF, format!("\n% {kind}\n").as_bytes()].concat())
}

/// The one line's text on a new delivery, which is cancelled so the source can deliver again.
async fn delivered_text(client: &Client, source: &Value) -> String {
    let created = client.post("/api/v1/deliveries", source.clone()).await;
    let created = created.expect(201);
    let cancel = format!("/api/v1/deliveries/{}/cancel", text(&created["id"]));
    post_empty(client, &cancel).await.expect(200);
    let lines = created["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 1, "{created}");
    text(&lines[0]["description"]).to_owned()
}

fn clear_sku_name(app: &TestApp, sku_id: &str) {
    // The API refuses an empty name; older rows can still hold one.
    app.sql("UPDATE skus SET name = '' WHERE id = $1::uuid", &[sku_id]);
}

#[actix_web::test]
async fn test_layby_delivery_line_prints_the_sku_name_then_its_ref() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let item = receive(&app, &owner, "TXT-LAYBY", 1, "Kramerville").await;
    let (sku_id, name) = (text(&item["id"]), text(&item["name"]));
    set_retail_price(&owner, sku_id, "1000.00").await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    let customer_id = create_customer(&owner, "Delivery Layby Customer").await;
    let mut payload = layby_payload(&customer_id, &location_id, sku_id, "500.00");
    payload["hold_stock"] = json!(false);
    let layby = owner.post("/api/v1/laybys", payload).await.expect(201);
    let source =
        json!({"source_type": "layby", "layby_id": layby["id"], "location_id": location_id});

    assert!(!["", "TXT-LAYBY"].contains(&name));
    assert_eq!(delivered_text(&owner, &source).await, name);

    clear_sku_name(&app, sku_id);
    assert_eq!(delivered_text(&owner, &source).await, "TXT-LAYBY");
}

#[actix_web::test]
async fn test_sales_order_delivery_line_prints_its_description_then_the_sku_text() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (order, sku_id) = open_held_order(&app, &owner, "TXT-SO", Some("575.00")).await;
    let sku_path = format!("/api/v1/skus/{sku_id}");
    let item = owner.get(&sku_path).await.expect(200);
    let sku_name = text(&item["name"]);
    let source = json!({
        "source_type": "sales_order",
        "sales_order_id": order["id"],
        "location_id": app.location_id(&owner, "Kramerville").await,
    });
    let describe_line = |words: &str| {
        let changed = app.sql(
            "UPDATE sales_order_lines SET description = $2 WHERE sales_order_id = $1::uuid",
            &[text(&order["id"]), words],
        );
        assert_eq!(changed, 1);
    };

    describe_line("Typed on the order");
    assert_eq!(delivered_text(&owner, &source).await, "Typed on the order");

    describe_line("");
    assert!(!["", "TXT-SO"].contains(&sku_name));
    assert_eq!(delivered_text(&owner, &source).await, sku_name);

    clear_sku_name(&app, &sku_id);
    assert_eq!(delivered_text(&owner, &source).await, "TXT-SO");
}

async fn order_on_water(client: &Client) -> Value {
    let supplier_id = create_supplier(client, "Landing Paths Supplier").await;
    let item = sku("PATH-1").create(client).await;
    let order = raise_order(
        client,
        &supplier_id,
        json!([order_line(&item, 2, "100.00")]),
    )
    .await;
    ship_order(client, &order).await;
    order
}

async fn land(
    client: &Client,
    order: &Value,
    currencies: [&str; 3],
    pdfs: &[Vec<u8>; 3],
) -> Response {
    let bill = |kind: usize| [INVOICE_NUMBERS[kind], AMOUNTS[kind], currencies[kind]];
    let form = landing_form("20.00", bill(0), bill(1), bill(2));
    let files = [
        (
            "factory_file",
            "factory.pdf",
            "application/pdf",
            &pdfs[0][..],
        ),
        (
            "freight_file",
            "freight.pdf",
            "application/pdf",
            &pdfs[1][..],
        ),
        (
            "clearance_file",
            "clearance.pdf",
            "application/pdf",
            &pdfs[2][..],
        ),
    ];
    let request = client.request(Method::POST, &format!("{}/land", order_path(order)));
    request.multipart(&form, &files).send().await
}

/// Every file in the app's storage folder.
fn stored_files(app: &TestApp) -> BTreeSet<PathBuf> {
    fn walk(folder: &Path, found: &mut BTreeSet<PathBuf>) {
        // Nothing was ever stored: no folder yet.
        for entry in fs::read_dir(folder).into_iter().flatten() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, found);
            } else {
                found.insert(path.canonicalize().unwrap());
            }
        }
    }
    let mut found = BTreeSet::new();
    walk(app.fakes().storage.folder(), &mut found);
    found
}

fn count(app: &TestApp, table: &str) -> Value {
    app.value(
        &format!("SELECT to_jsonb(count(*)) AS value FROM {table}"),
        &[],
    )
}

#[actix_web::test]
async fn test_landing_without_every_bill_pdf_is_refused_and_stores_nothing() {
    for missing in 0..KINDS.len() {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let order = order_on_water(&owner).await;
        let files_before = stored_files(&app);
        let journals_before = count(&app, "journal_entries");
        let mut sent = pdfs();
        sent[missing].clear();

        let refused = land(&owner, &order, ["ZAR"; 3], &sent).await;

        let kind = KINDS[missing];
        assert_eq!(refused.status(), 400, "{kind}: {}", refused.text());
        assert_eq!(
            refused.json()["detail"],
            "All three bill PDFs are required",
            "{kind}"
        );
        let stored = owner.get(&order_path(&order)).await.json();
        assert_eq!(stored["status"], "on_water", "{kind}");
        assert_eq!(stored["bills"], json!([]), "{kind}");
        assert_eq!(
            stored["lines"][0].get("unit_cost_zar"),
            Some(&Value::Null),
            "{kind}"
        );
        assert_eq!(count(&app, "landing_bills"), 0, "{kind}");
        assert_eq!(count(&app, "journal_entries"), journals_before, "{kind}");
        assert_eq!(stored_files(&app), files_before, "{kind}");
    }
}

#[actix_web::test]
async fn test_each_landing_bill_keeps_its_own_pdf_path_and_currency() {
    for foreign in 0..KINDS.len() {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let order = order_on_water(&owner).await;
        let files_before = stored_files(&app);
        // One foreign currency per landing, so moving it shows whose currency is stored where.
        let mut currencies = ["ZAR"; 3];
        currencies[foreign] = "USD";
        let sent = pdfs();

        land(&owner, &order, currencies, &sent).await.expect(200);

        let order_id = text(&order["id"]);
        let bills = app.rows(
            "SELECT kind, invoice_number, amount::text AS amount, currency, pdf_storage_key
             FROM landing_bills WHERE po_id = $1::uuid",
            &[order_id],
        );
        assert_eq!(bills.len(), KINDS.len(), "{bills:?}");
        let mut stored = BTreeSet::new();
        for (index, kind) in KINDS.into_iter().enumerate() {
            let bill = bills.iter().find(|bill| bill["kind"] == kind);
            let bill = bill.unwrap_or_else(|| panic!("no {kind} bill: {bills:?}"));
            assert_eq!(bill["invoice_number"], INVOICE_NUMBERS[index]);
            assert_eq!(dec(text(&bill["amount"])), dec(AMOUNTS[index]));
            assert_eq!(bill["currency"], currencies[index]);
            let key = text(&bill["pdf_storage_key"]);
            let (_, name) = key
                .rsplit_once(&format!("/landing-bills/{order_id}/{kind}-"))
                .unwrap_or_else(|| panic!("{key}"));
            let id = name.strip_suffix(".pdf").unwrap();
            assert_eq!(id.len(), 36, "{key}");
            assert!(id.parse::<Uuid>().is_ok(), "{key}");
            assert_eq!(fs::read(key).unwrap(), sent[index], "{kind}");
            stored.insert(Path::new(key).canonicalize().unwrap());
        }
        let added: BTreeSet<_> = &stored_files(&app) - &files_before;
        assert_eq!(added, stored);
    }
}
