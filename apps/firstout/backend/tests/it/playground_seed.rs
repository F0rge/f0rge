//! The demo business that `SEED_PLAYGROUND` fills at startup.

use firstout_backend::application::startup;
use serde_json::Value;

use crate::support::{Client, TestApp};

const SUPPLIER: &str = "Playground Imports";
const TABLE: &str = "PG-TABLE";
const CHAIR: &str = "PG-CHAIR";
const PACK_MARKER: &str = "PG-SOFA";
const SOFA_PACK_MARKER: &str = "VEL-SOFA-LONDON";
const PROFORMA: &str = "PF-PLAY-001";
const BI_MARKER: &str = "VEL-BI-V1";
/// The sizes of Python's `BI_SKUS`, `BI_SUPPLIERS` and `BI_CUSTOMERS`.
const BI_SKUS: usize = 110;
const BI_SUPPLIERS: usize = 12;
const BI_CUSTOMERS: usize = 32;

fn count(app: &TestApp, table: &str) -> usize {
    app.rows(&format!("SELECT id FROM {table}"), &[]).len()
}

/// The only SKU with this reference.
fn sku(app: &TestApp, our_ref: &str) -> Value {
    let mut found = app.rows(
        "SELECT id, category, photo_storage_key FROM skus WHERE our_ref = $1",
        &[our_ref],
    );
    assert_eq!(found.len(), 1, "{our_ref}");
    found.remove(0)
}

fn skus_starting(app: &TestApp, prefix: &str) -> usize {
    let query = "SELECT id FROM skus WHERE starts_with(our_ref, $1)";
    app.rows(query, &[prefix]).len()
}

fn on_hand(app: &TestApp, our_ref: &str, location: &str) -> Vec<Value> {
    app.rows(
        "SELECT s.on_hand::float8 AS on_hand FROM location_stock s
         JOIN skus k ON k.id = s.sku_id JOIN locations l ON l.id = s.location_id
         WHERE k.our_ref = $1 AND l.name = $2 AND NOT l.is_archived",
        &[our_ref, location],
    )
}

/// The IDs of the playground's supplier and proforma, each the only one of its name.
async fn markers(app: &TestApp, owner: &Client) -> (Value, Value) {
    let mut suppliers = app.rows("SELECT id FROM suppliers WHERE name = $1", &[SUPPLIER]);
    assert_eq!(suppliers.len(), 1);
    let proformas = owner.get("/api/v1/proformas").await.expect(200);
    let proformas: Vec<&Value> = proformas
        .as_array()
        .unwrap()
        .iter()
        .filter(|proforma| proforma["invoice_number"] == PROFORMA)
        .collect();
    assert_eq!(proformas.len(), 1);
    (suppliers.remove(0)["id"].take(), proformas[0]["id"].clone())
}

/// Python calls the seed service; here the startup that runs it, as the server does.
#[actix_web::test]
async fn test_playground_seed_creates_demo_path_and_is_idempotent() {
    let app = TestApp::with_config(|config| config.seed_playground = true).await;
    let owner = app.owner().await;
    startup::run(app.state()).unwrap();

    let first = markers(&app, &owner).await;
    let table = sku(&app, TABLE);
    sku(&app, CHAIR);
    for (our_ref, location, quantity) in [
        (TABLE, "Kramerville", 1.0),
        (CHAIR, "Kramerville", 2.0),
        (TABLE, "Bedfordview", 0.0),
    ] {
        let stock = on_hand(&app, our_ref, location);
        assert_eq!(stock.len(), 1, "{our_ref} at {location}");
        assert_eq!(
            stock[0]["on_hand"].as_f64(),
            Some(quantity),
            "{our_ref} at {location}"
        );
    }

    assert_eq!(sku(&app, PACK_MARKER)["category"], "Seating");
    let has_photo = |sku: &Value| {
        !sku["photo_storage_key"]
            .as_str()
            .unwrap_or_default()
            .is_empty()
    };
    let london = sku(&app, SOFA_PACK_MARKER);
    assert!(has_photo(&london));
    assert_eq!(london["category"], "Seating");
    let sofas = skus_starting(&app, "VEL-SOFA-");
    assert!(sofas >= 10, "{sofas}");

    let bi_marker = sku(&app, BI_MARKER);
    assert!(has_photo(&bi_marker));
    assert_eq!(skus_starting(&app, "VEL-BI-"), BI_SKUS);
    assert!(count(&app, "suppliers") >= BI_SUPPLIERS);
    assert!(count(&app, "customers") >= BI_CUSTOMERS);
    assert!(count(&app, "laybys") >= 10);

    startup::run(app.state()).unwrap();

    assert_eq!(markers(&app, &owner).await, first);
    for (our_ref, before) in [
        (TABLE, &table),
        (SOFA_PACK_MARKER, &london),
        (BI_MARKER, &bi_marker),
    ] {
        assert_eq!(sku(&app, our_ref)["id"], before["id"], "{our_ref}");
    }
    assert_eq!(skus_starting(&app, "VEL-SOFA-"), sofas);
    assert_eq!(skus_starting(&app, "VEL-BI-"), BI_SKUS);
}
