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

struct ScratchDir(std::path::PathBuf);

impl ScratchDir {
    fn new() -> Self {
        let path =
            std::env::temp_dir().join(format!("firstout-playground-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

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

#[actix_web::test]
async fn playground_refuses_remote_configuration_before_writing() {
    for configure in [
        (|config: &mut firstout_backend::config::Config| {
            config.direct_database_url = "postgresql://db.invalid/firstout".into();
        }) as fn(&mut firstout_backend::config::Config),
        |config| config.bucket_name = "synthetic-remote-bucket".into(),
        |config| {
            config.direct_database_url = "postgresql://localhost/firstout?hostaddr=192.0.2.1".into()
        },
    ] {
        let app = TestApp::unseeded(|config| {
            config.seed_playground = true;
            configure(config);
        })
        .await;
        let error = startup::run(app.state()).unwrap_err();
        assert_eq!(
            error.to_string(),
            "Playground seed requires a local database and local storage"
        );
        assert_eq!(count(&app, "users"), 0);
        assert_eq!(count(&app, "suppliers"), 0);
        assert_eq!(count(&app, "skus"), 0);
        assert!(app.fakes().storage.calls().is_empty());
    }
}

#[actix_web::test]
async fn playground_leaves_disabled_seed_off_and_requires_its_home_owner() {
    let disabled = TestApp::new().await;
    assert!(!disabled.state().config().seed_playground);
    startup::run(disabled.state()).unwrap();
    assert_eq!(count(&disabled, "skus"), 0);
    assert_eq!(count(&disabled, "suppliers"), 0);
    assert_eq!(count(&disabled, "books_events"), 0);
    assert!(disabled.fakes().storage.calls().is_empty());

    let app = TestApp::with_config(|config| {
        config.seed_playground = true;
        config.seed_owner_email = "demo-owner@example.com".into();
    })
    .await;
    let other_team = app.add_team("other-playground");
    let user = app.create_staff("demo-owner@example.com", "owner");
    app.sql(
        "UPDATE memberships SET team_id = $1::uuid, is_legacy_home = false
         WHERE user_id = $2::uuid",
        &[&other_team.to_string(), &user.to_string()],
    );
    let error = startup::run(app.state()).unwrap_err();
    assert_eq!(
        error.to_string(),
        "Owner user not found for playground seed"
    );
    assert_eq!(count(&app, "suppliers"), 0);
    assert_eq!(count(&app, "skus"), 0);
    assert!(app.fakes().storage.calls().is_empty());
}

#[actix_web::test]
async fn playground_without_walk_in_leaves_the_committed_base_steps() {
    let app = TestApp::unseeded(|config| config.seed_playground = true).await;
    assert!(!app.state().config().seed_boot_fixtures);
    let error = startup::run(app.state()).unwrap_err();
    assert_eq!(error.to_string(), "Walk-in customer not seeded");
    let quantity = on_hand(&app, TABLE, "Bedfordview");
    assert_eq!(quantity.len(), 1);
    assert_eq!(quantity[0]["on_hand"], 1.0);
    assert_eq!(count(&app, "tax_invoices"), 1);
    assert_eq!(count(&app, "payments"), 1);
    assert_eq!(count(&app, "bills"), 0);
    assert_eq!(count(&app, "bank_imports"), 0);
    assert_eq!(skus_starting(&app, "VEL-BI-"), 0);
}

#[actix_web::test]
async fn playground_keeps_partial_markers_across_restart() {
    let app = TestApp::with_config(|config| config.seed_playground = true).await;
    let owner = app.owner().await;
    app.sql(
        "UPDATE locations SET is_archived = true, archived_at = now() WHERE name = 'Bedfordview'",
        &[],
    );
    let error = startup::run(app.state()).unwrap_err();
    assert_eq!(error.to_string(), "Location Bedfordview not found");
    let base_before = markers(&app, &owner).await;
    let first_table = sku(&app, TABLE);
    assert_eq!(count(&app, "purchase_orders"), 1);
    assert_eq!(count(&app, "bank_imports"), 0);
    assert_eq!(count(&app, "location_stock"), 0);
    app.sql(
        "UPDATE locations SET is_archived = false, archived_at = NULL WHERE name = 'Bedfordview'",
        &[],
    );
    owner
        .post(
            "/api/v1/skus",
            serde_json::json!({
                "our_ref": BI_MARKER,
                "our_barcode": "partial-bi-marker",
                "name": "Partial BI marker",
                "design": "Partial BI marker",
            }),
        )
        .await
        .expect(201);

    for _ in 0..2 {
        let restarted = app.state_with_pool(2);
        startup::run(&restarted).unwrap();
        assert_eq!(markers(&app, &owner).await, base_before);
        assert_eq!(sku(&app, TABLE)["id"], first_table["id"]);
        assert_eq!(sku(&app, PACK_MARKER)["category"], "Seating");
        assert_eq!(count(&app, "purchase_orders"), 1);
        assert_eq!(count(&app, "bank_imports"), 0);
        assert_eq!(skus_starting(&app, "VEL-BI-"), 1);
        assert!(count(&app, "suppliers") >= BI_SUPPLIERS);
        assert!(count(&app, "customers") >= BI_CUSTOMERS);
        assert_eq!(
            app.rows(
                "SELECT id FROM laybys WHERE starts_with(notes, $1)",
                &[BI_MARKER]
            )
            .len(),
            0
        );
    }
}

#[actix_web::test]
async fn playground_restart_preserves_demo_data_and_loopback_permissions() {
    use firstout_backend::{
        app, application::suppliers, domain::suppliers::NewSupplier,
        infrastructure::pdf::placeholder,
    };
    use serde_json::json;

    use crate::support::OWNER_EMAIL;

    let cross_email = "demo-owner@sibling.example.com";
    let app = TestApp::with_config(|config| {
        config.seed_playground = true;
        config.seed_owner_email = cross_email.into();
    })
    .await;
    app.fakes().clock.freeze("2026-03-01T22:30:00Z");
    let other_team = app.add_team("sibling-demo");
    let cross_actor = app.create_staff(cross_email, "till").to_string();
    let firstout = app.team_id().to_string();
    app.sql(
        "UPDATE users SET team_id = $1::uuid WHERE id = $2::uuid",
        &[&other_team.to_string(), &cross_actor],
    );
    app.sql(
        "UPDATE memberships SET is_legacy_home = false, role = 'owner'
         WHERE team_id = $1::uuid AND user_id = $2::uuid",
        &[&firstout, &cross_actor],
    );
    app.sql(
        "INSERT INTO memberships (id, team_id, user_id, role, permission_source, is_disabled,
            is_legacy_home, created_at, updated_at)
         VALUES (gen_random_uuid(), $1::uuid, $2::uuid, 'till', 'legacy', false, true, now(), now())",
        &[&other_team.to_string(), &cross_actor],
    );
    app.state()
        .tx(Some(other_team), |tx| {
            suppliers::create(
                tx,
                &NewSupplier {
                    name: SUPPLIER.into(),
                    default_currency: Some("ZAR".into()),
                    ..Default::default()
                },
            )
        })
        .unwrap();
    startup::run(app.state()).unwrap();

    // The base and BI packs both file till invoices and payments as startup.
    let demo_events = |app: &TestApp| {
        app.rows(
            "SELECT e.document_type, e.actor_user_id FROM books_events e
         WHERE e.action = 'created' AND (
             (e.document_type = 'invoice' AND e.document_id IN (
                 SELECT id FROM tax_invoices WHERE source = 'till'
             )) OR (e.document_type = 'payment' AND e.document_id IN (
                 SELECT p.id FROM payments p JOIN tax_invoices i ON i.id = p.invoice_id
                 WHERE i.source = 'till'
             ))
         ) ORDER BY e.document_type, e.document_id",
            &[],
        )
    };
    let demo = demo_events(&app);
    for kind in ["invoice", "payment"] {
        let events: Vec<_> = demo
            .iter()
            .filter(|row| row["document_type"] == kind)
            .collect();
        assert_eq!(events.len(), 27, "{kind}");
        assert!(
            events.iter().all(|row| row["actor_user_id"].is_null()),
            "{kind}"
        );
    }

    let table = sku(&app, TABLE);
    let balances = app.rows(
        "SELECT reference, amount_zar::float8 AS amount, matched_payment_id IS NOT NULL AS matched,
                transaction_date::text AS day
         FROM bank_import_lines ORDER BY reference",
        &[],
    );
    assert_eq!(
        balances,
        [
            json!({"reference":"REF-PG-BILL", "amount":-1850, "matched":true, "day":"2026-03-02"}),
            json!({"reference":"REF-PG-INV", "amount":2300, "matched":true, "day":"2026-03-02"}),
            json!({"reference":"REF-PG-UNMATCHED", "amount":500, "matched":false, "day":"2026-03-02"}),
        ]
    );
    assert_eq!(count(&app, "purchase_orders"), 43);
    let first_bi_order = app.rows(
        "SELECT l.currency, l.amount::text AS amount,
                (o.ordered_at AT TIME ZONE 'UTC')::text AS ordered,
                (o.on_water_at AT TIME ZONE 'UTC')::text AS on_water,
                (o.landed_at AT TIME ZONE 'UTC')::text AS landed,
                (o.received_at AT TIME ZONE 'UTC')::text AS received
         FROM landing_bills l JOIN purchase_orders o ON o.id = l.po_id
         WHERE l.invoice_number = 'BI-FAC-001'",
        &[],
    );
    assert_eq!(
        first_bi_order,
        [json!({
            "currency": "EUR", "amount": "27106.2400",
            "ordered": "2025-05-05 22:30:00", "on_water": "2025-05-27 22:30:00",
            "landed": "2025-07-25 22:30:00", "received": "2025-08-03 22:30:00",
        })]
    );
    assert_eq!(
        app.value(
            "SELECT to_jsonb(count(*)) AS value FROM purchase_orders
             WHERE on_water_at > ordered_at AND landed_at > on_water_at AND received_at > landed_at
             AND received_at < '2026-03-01'::timestamptz",
            &[],
        ),
        42,
    );
    assert_eq!(
        app.value(
            "SELECT to_jsonb(count(*)) AS value FROM location_stock s JOIN skus k ON s.sku_id = k.id
             WHERE starts_with(k.our_ref, $1) AND s.updated_at = '2025-07-24 22:30:00'::timestamp",
            &["VEL-BI-"],
        ),
        14,
    );
    assert_eq!(
        app.value(
            "SELECT to_jsonb(count(DISTINCT i.id)) AS value FROM tax_invoices i
             JOIN invoice_lines l ON l.invoice_id = i.id
             WHERE l.description = 'VEL-BI-V1 trade dining specification'
             AND i.amount_paid = round(i.total_inc_vat * 0.4, 2) AND l.sku_id IS NULL",
            &[],
        ),
        8,
    );
    for table in [
        "skus",
        "customers",
        "proformas",
        "bills",
        "purchase_orders",
        "transfers",
        "tax_invoices",
        "laybys",
    ] {
        assert!(
            app.rows(
                &format!("SELECT id FROM {table} WHERE team_id = $1::uuid"),
                &[&other_team.to_string()]
            )
            .is_empty(),
            "{table}"
        );
    }
    assert_eq!(
        app.rows(
            "SELECT id FROM suppliers WHERE team_id = $1::uuid",
            &[&other_team.to_string()]
        )
        .len(),
        1
    );

    let key = app.value(
        "SELECT to_jsonb(pdf_storage_key) AS value FROM proformas WHERE invoice_number = $1",
        &[PROFORMA],
    );
    let key = key.as_str().unwrap();
    let storage = &app.state().ports().storage;
    let stub = b"%PDF-1.4 stub";
    storage.overwrite(app.team_id(), key, stub).unwrap();
    let other_proforma = uuid::Uuid::new_v4();
    let other_key = storage
        .save(
            app.team_id(),
            &format!("proformas/{other_proforma}.pdf"),
            stub,
        )
        .unwrap();
    app.sql(
        "INSERT INTO proformas (id, supplier_id, invoice_number, invoice_date, currency,
            pdf_storage_key, is_archived, team_id, created_at, updated_at)
         SELECT $1::uuid, supplier_id, 'UNRELATED-LOCAL', invoice_date, currency,
            $2, false, team_id, now(), now()
         FROM proformas WHERE invoice_number = $3",
        &[&other_proforma.to_string(), &other_key, PROFORMA],
    );
    let foreign_key = storage
        .save(other_team, "foreign-canary.pdf", stub)
        .unwrap();
    let landing = app.rows(
        "SELECT pdf_storage_key FROM landing_bills WHERE invoice_number = 'PG-FACTORY-001'",
        &[],
    );
    let landing_key = landing[0]["pdf_storage_key"].as_str().unwrap();
    app.sql(
        "UPDATE landing_bills SET pdf_storage_key = $1 WHERE invoice_number = 'PG-FREIGHT-001'",
        &[&foreign_key],
    );

    // A verified directory row is insufficient when the home membership is disabled
    // or its role has been demoted. The existing fixture stub must survive both refusals.
    let before_refusal = app.fakes().storage.calls();
    for (disabled, role) in [("true", "owner"), ("false", "till")] {
        app.sql(
            "UPDATE memberships SET is_disabled = $1::bool, role = $2
             WHERE team_id = $3::uuid AND user_id = $4::uuid",
            &[disabled, role, &firstout, &cross_actor],
        );
        let error = startup::run(app.state()).unwrap_err();
        assert_eq!(
            error.to_string(),
            "Playground seed requires an active home owner"
        );
        assert_eq!(app.fakes().storage.calls(), before_refusal);
    }
    app.sql(
        "UPDATE memberships SET role = 'owner'
         WHERE team_id = $1::uuid AND user_id = $2::uuid",
        &[&firstout, &cross_actor],
    );
    assert_eq!(
        storage.read(app.team_id(), key).unwrap().as_deref(),
        Some(stub.as_slice())
    );

    // A fixture-shaped reference with a symlink outside the storage root is skipped.
    let outside_files = ScratchDir::new();
    let outside = outside_files.0.join("fixture-canary.pdf");
    std::fs::write(&outside, stub).unwrap();
    std::fs::remove_file(landing_key).unwrap();
    std::os::unix::fs::symlink(&outside, landing_key).unwrap();
    let clearance_key = app.value(
        "SELECT to_jsonb(pdf_storage_key) AS value FROM landing_bills WHERE invoice_number = 'PG-CLEARANCE-001'",
        &[],
    );
    let clearance_key = clearance_key.as_str().unwrap();
    storage
        .overwrite(app.team_id(), clearance_key, stub)
        .unwrap();

    // The seed reuses a supplier regardless of case. Only the original wave
    // should be eligible for a replacement PDF on restart.
    let bi_key =
        |number: &str| {
            app.value(
            "SELECT to_jsonb(pdf_storage_key) AS value FROM landing_bills WHERE invoice_number=$1",
            &[number],
        ).as_str().unwrap().to_owned()
        };
    let bi_fixture = bi_key("BI-FAC-001");
    let other_orders = app.rows(
        "SELECT l.invoice_number FROM landing_bills l
         JOIN purchase_orders po ON po.id = l.po_id
         WHERE l.invoice_number LIKE 'BI-FAC-%' AND po.supplier_id <> (
             SELECT first_po.supplier_id FROM purchase_orders first_po
             JOIN landing_bills first_bill ON first_bill.po_id = first_po.id
             WHERE first_bill.invoice_number = 'BI-FAC-001'
         ) ORDER BY l.invoice_number LIMIT 2",
        &[],
    );
    let other_number = other_orders[0]["invoice_number"].as_str().unwrap();
    let changed_number = other_orders[1]["invoice_number"].as_str().unwrap();
    let bi_other = bi_key(other_number);
    let bi_changed = bi_key(changed_number);
    let bi_valid = bi_key("BI-FRT-001");
    let bi_large = bi_key("BI-CLR-001");
    let valid_bytes = storage.read(app.team_id(), &bi_valid).unwrap().unwrap();
    assert!(placeholder::is_openable(&valid_bytes));
    let large_bytes = vec![b'x'; 8 * 1024 * 1024 + 1];
    storage
        .overwrite(app.team_id(), &bi_large, &large_bytes)
        .unwrap();
    for target in [&bi_fixture, &bi_other, &bi_changed] {
        storage.overwrite(app.team_id(), target, stub).unwrap();
    }
    assert_eq!(
        app.sql(
            "UPDATE suppliers SET name=lower(name)
         WHERE id = (SELECT po.supplier_id FROM purchase_orders po
                     JOIN landing_bills l ON po.id=l.po_id WHERE l.invoice_number='BI-FAC-001')",
            &[],
        ),
        1
    );
    // Keep a plausible supplier, valid file path and known catalogue SKUs.
    // The second order has a different bill number, the third different quantities.
    assert_eq!(
        app.sql(
            "UPDATE landing_bills SET invoice_number='BI-FAC-999' WHERE invoice_number=$1",
            &[other_number],
        ),
        1
    );
    assert!(
        app.sql(
            "UPDATE po_lines SET qty=qty+1
         WHERE po_id=(SELECT po_id FROM landing_bills WHERE invoice_number=$1)",
            &[changed_number],
        ) > 0
    );

    let persisted = |app: &TestApp| {
        [
            "skus",
            "suppliers",
            "customers",
            "purchase_orders",
            "transfers",
            "tax_invoices",
            "payments",
            "laybys",
            "bills",
            "bank_imports",
            "books_events",
            "journal_entries",
        ]
        .map(|table| app.rows(&format!("SELECT id FROM {table} ORDER BY id"), &[]))
    };
    let before = persisted(&app);
    let restarted = app.state_with_pool(2);
    startup::run(&restarted).unwrap();
    assert_eq!(persisted(&app), before);
    let repaired = storage.read(app.team_id(), key).unwrap().unwrap();
    assert!(placeholder::is_openable(&repaired));
    assert_ne!(repaired, stub);
    assert_eq!(
        storage.read(app.team_id(), &other_key).unwrap().as_deref(),
        Some(stub.as_slice())
    );
    assert_eq!(
        storage.read(other_team, &foreign_key).unwrap().as_deref(),
        Some(stub.as_slice())
    );
    assert_eq!(std::fs::read(&outside).unwrap(), stub);
    assert!(std::fs::symlink_metadata(landing_key).unwrap().is_symlink());
    let clearance = storage.read(app.team_id(), clearance_key).unwrap().unwrap();
    assert!(placeholder::is_openable(&clearance));
    let read = |key: &str| storage.read(app.team_id(), key).unwrap().unwrap();
    assert_eq!(
        (
            placeholder::is_openable(&read(&bi_fixture)),
            read(&bi_other) == stub,
            read(&bi_changed) == stub,
            read(&bi_valid) == valid_bytes,
            read(&bi_large) == large_bytes
        ),
        (true, true, true, true, true),
        "repaired mixed-case fixture, untouched unrelated number, changed lines, valid file, oversize file"
    );

    let owner = app.token_for(OWNER_EMAIL).sign();
    let server = actix_web::HttpServer::new(move || app::create(restarted.clone()))
        .workers(1)
        .bind(("127.0.0.1", 0))
        .unwrap();
    let base = format!("http://{}", server.addrs()[0]);
    let server = server.run();
    let handle = server.handle();
    actix_web::rt::spawn(server);
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let get = |path: &str| client.get(format!("{base}{path}")).header("host", "test");
    assert_eq!(get("/api/v1/health").send().await.unwrap().status(), 200);
    let london = sku(&app, SOFA_PACK_MARKER);
    let path = format!("/api/v1/skus/{}/photo", london["id"].as_str().unwrap());
    assert_eq!(get(&path).send().await.unwrap().status(), 401);
    let photo = get(&path).bearer_auth(owner).send().await.unwrap();
    assert_eq!(photo.status(), 200);
    assert!(photo.bytes().await.unwrap().starts_with(b"\xff\xd8"));
    let stored = get(&format!("/api/v1/skus/{}", table["id"].as_str().unwrap()))
        .bearer_auth(app.token_for(OWNER_EMAIL).sign())
        .send()
        .await
        .unwrap();
    assert_eq!(stored.status(), 200);
    assert_eq!(stored.json::<Value>().await.unwrap()["our_ref"], TABLE);
    assert_eq!(demo_events(&app), demo);
    let showroom = app.location_id(&app.owner().await, "Bedfordview").await;
    let sofa = sku(&app, PACK_MARKER);
    let sale_payload = json!({
        "location_id": showroom,
        "lines": [{"sku_id": sofa["id"], "qty": 1}],
        "tender": "cash",
    });
    let sale_request = || {
        client
            .post(format!("{base}/api/v1/till/sales"))
            .header("host", "test")
            .json(&sale_payload)
    };
    let stock_before = on_hand(&app, PACK_MARKER, "Bedfordview");
    assert_eq!(sale_request().send().await.unwrap().status(), 401);
    let sibling_sale = sale_request()
        .bearer_auth(app.token_for(cross_email).sign())
        .send()
        .await
        .unwrap();
    assert_eq!(sibling_sale.status(), 404);
    assert_eq!(demo_events(&app), demo);
    assert_eq!(on_hand(&app, PACK_MARKER, "Bedfordview"), stock_before);
    assert_eq!(persisted(&app), before);
    let home_org = app.value(
        "SELECT to_jsonb(clerk_org_id) AS value FROM teams WHERE id = $1::uuid",
        &[&firstout],
    );
    let home_org = home_org.as_str().unwrap();
    let cross_token = app
        .token_for(cross_email)
        .organisation(home_org, "firstout")
        .sign();
    for (token, actor) in [
        (
            app.token_for(OWNER_EMAIL).sign(),
            app.person(OWNER_EMAIL).to_string(),
        ),
        (cross_token, cross_actor),
    ] {
        let sale = sale_request().bearer_auth(token).send().await.unwrap();
        let status = sale.status();
        let sale = sale.json::<Value>().await.unwrap();
        assert_eq!(status, 201, "{sale}");
        for (kind, id) in [
            ("invoice", &sale["invoice_id"]),
            ("payment", &sale["payment_id"]),
        ] {
            let rows = app.rows(
                "SELECT actor_user_id, team_id FROM books_events
                 WHERE document_type = $1 AND document_id = $2::uuid AND action = 'created'",
                &[kind, id.as_str().unwrap()],
            );
            assert_eq!(
                rows,
                [json!({"actor_user_id": actor, "team_id": firstout})],
                "{kind}"
            );
        }
    }
    handle.stop(false).await;
}

#[actix_web::test]
async fn playground_required_photo_failure_preserves_the_sofa_marker_on_restart() {
    use firstout_backend::{
        config::{Config, TenantIsolation},
        state::AppState,
    };
    use serde_json::json;
    use std::{fs, path::Path, process::Command};

    // Run startup in a child with its own working directory. Parallel tests keep
    // using the repository samples, and the child's config has no remote adapters.
    if let Ok(url) = std::env::var("FO_PLAYGROUND_PHOTO_TEST_DATABASE") {
        let address = reqwest::Url::parse(&url).unwrap();
        assert!(
            matches!(
                address.host_str(),
                Some("127.0.0.1" | "localhost" | "[::1]")
            ) && address.path().starts_with("/fo_")
                && address.username() == "fo_test_app"
        );
        let state = AppState::production(Config {
            database_url: url,
            tenant_isolation_mode: TenantIsolation::Enforced,
            seed_playground: true,
            frontend_proxy_secret: "test-local-playground-photo".into(),
            ..Config::default()
        });
        let result = startup::run(&state);
        if std::env::var_os("FO_PLAYGROUND_EXPECT_MISSING").is_some() {
            assert!(
                result
                    .unwrap_err()
                    .to_string()
                    .starts_with("Cannot read playground sample photo:")
            );
        } else {
            result.unwrap();
        }
        return;
    }

    let app = TestApp::new().await;
    let working = ScratchDir::new();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/playground_photos");
    let photos = working.0.join("data/playground_photos");
    fs::create_dir_all(&photos).unwrap();
    let required = "london-3s.jpg";
    for entry in fs::read_dir(&source).unwrap() {
        let entry = entry.unwrap();
        if entry.path().extension().is_some_and(|ext| ext == "jpg") && entry.file_name() != required
        {
            fs::copy(entry.path(), photos.join(entry.file_name())).unwrap();
        }
    }

    let start = |missing: bool| {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["playground_seed::playground_required_photo_failure_preserves_the_sofa_marker_on_restart", "--exact", "--nocapture"])
            .current_dir(&working.0)
            .env_clear()
            .env("FO_PLAYGROUND_PHOTO_TEST_DATABASE", app.app_url());
        if missing {
            command.env("FO_PLAYGROUND_EXPECT_MISSING", "1");
        }
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
    };
    let marker_state = || {
        app.rows(
        "SELECT k.id, k.category, k.retail_ex_vat::text AS retail, k.wholesale_ex_vat::text AS wholesale,
                k.photo_storage_key, s.on_hand::text AS on_hand, s.unit_cost_zar::text AS cost
         FROM skus k JOIN location_stock s ON k.id = s.sku_id
         JOIN locations l ON l.id = s.location_id
         WHERE k.our_ref = $1 AND l.name = 'Bedfordview'",
        &[SOFA_PACK_MARKER],
    )
    };
    let minotti = || {
        app.rows(
            "SELECT id FROM bills WHERE supplier_ref = 'VEL-MINOTTI-001'",
            &[],
        )
    };

    start(true);
    let stopped = marker_state();
    let london = sku(&app, SOFA_PACK_MARKER);
    assert_eq!(
        stopped,
        [json!({
            "id": london["id"], "category": "Seating", "retail": "68500.0000",
            "wholesale": "47950.00", "photo_storage_key": null,
            "on_hand": "2.0000", "cost": "27400.0000",
        })]
    );
    assert_eq!(skus_starting(&app, "VEL-SOFA-"), 1);
    assert_eq!(skus_starting(&app, "VEL-BI-"), 0);
    assert!(minotti().is_empty());

    fs::copy(source.join(required), photos.join(required)).unwrap();
    start(false);
    assert_eq!(marker_state(), stopped);
    assert_eq!(skus_starting(&app, "VEL-SOFA-"), 1);
    assert_eq!(skus_starting(&app, "VEL-BI-"), BI_SKUS);
    assert!(minotti().is_empty());
}
