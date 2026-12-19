//! What every document builds on: numbering, settings, stock rows, locks, signed selections
//! and stored files. No route reaches these yet, so the tests call them directly.

use std::{io::Cursor, sync::Barrier, thread};

use actix_web::{HttpResponse, body::to_bytes, http::StatusCode, test::TestRequest, web::Data};
use chrono::TimeDelta;
use diesel::{QueryDsl, RunQueryDsl};
use firstout_backend::{
    api::stored_files::{StoredImage, stored_document, stored_image},
    application::{
        numbering::allocate,
        party_archive::{require_active_customer, require_active_supplier},
        record_tokens, skus, team_settings,
    },
    domain::{
        error::{Error, Kind, Result},
        numbering::DocumentType,
        skus::{Lifecycle, SkuFilter},
        stored_files::{ImageSize, copy_path},
        team_settings::DEFAULT_VAT_RATE,
    },
    infrastructure::db::{
        Tx, location_stock, payment_terms::invoice_overdue, schema::tax_invoices, skus as sku_rows,
    },
    state::AppState,
};
use image::{DynamicImage, ImageFormat};
use rust_decimal::Decimal;
use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::support::{
    TestApp,
    factories::{skus::insert_sku, stock::put_on_hand},
};

fn d(value: &str) -> Decimal {
    value.parse().unwrap()
}

fn attempt<T>(app: &TestApp, work: impl FnOnce(&mut Tx<'_>) -> Result<T>) -> Result<T> {
    app.state().tx(Some(app.team_id()), work)
}

// Numbering.

#[actix_web::test]
async fn test_concurrent_allocate_does_not_collide() {
    let app = TestApp::new().await;
    let (state, team) = (app.state(), app.team_id());
    let start = Barrier::new(2);
    let number = || {
        state
            .tx(Some(team), |tx| {
                start.wait();
                allocate(tx, DocumentType::Transfer)
            })
            .unwrap()
    };
    let mut numbers = thread::scope(|scope| {
        let both = [scope.spawn(number), scope.spawn(number)];
        both.map(|one| one.join().unwrap())
    });
    numbers.sort();
    assert_eq!(numbers, ["TRF-0001", "TRF-0002"]);
}

#[actix_web::test]
async fn a_rolled_back_number_is_given_out_again() {
    let app = TestApp::new().await;
    let refused = attempt(&app, |tx| {
        assert_eq!(allocate(tx, DocumentType::Invoice)?, "INV-0001");
        Err::<(), _>(Error::validation("no"))
    });
    assert!(refused.is_err());
    assert_eq!(app.tx(|tx| allocate(tx, DocumentType::Invoice)), "INV-0001");
    assert_eq!(app.tx(|tx| allocate(tx, DocumentType::Invoice)), "INV-0002");
    let other = app.add_team("second");
    let number = app
        .state()
        .tx(Some(other), |tx| allocate(tx, DocumentType::Invoice));
    assert_eq!(number.unwrap(), "INV-0001");
}

// Settings.

#[actix_web::test]
async fn creating_the_settings_row_survives_a_failed_request() {
    let app = TestApp::new().await;
    let count = |table: &str| {
        app.value(
            &format!("SELECT to_jsonb(count(*)) AS value FROM {table}"),
            &[],
        )
    };
    assert_eq!(app.tx(team_settings::current_vat_rate), DEFAULT_VAT_RATE);
    assert_eq!(
        count("team_settings"),
        0,
        "reading the rate creates nothing"
    );

    let refused = attempt(&app, |tx| {
        let settings = team_settings::get_or_create(tx)?;
        assert_eq!(settings.legal_name, "Firstout");
        assert_eq!(settings.pick_priority, json!([]));
        assert_eq!(settings.payment_terms_days, 30);
        Err::<(), _>(Error::validation("no"))
    });
    assert!(refused.is_err());
    assert_eq!(count("team_settings"), 1);
    assert_eq!(
        count("document_sequences"),
        0,
        "only the settings row was committed"
    );

    app.sql("UPDATE team_settings SET vat_rate = 0.16", &[]);
    let (again, rate) = app.tx(|tx| {
        Ok((
            team_settings::get_or_create(tx)?,
            team_settings::current_vat_rate(tx)?,
        ))
    });
    assert_eq!(again.vat_rate.to_string(), "0.1600");
    assert_eq!(rate, d("0.16"));
    assert_eq!(count("team_settings"), 1);
    assert_eq!(count("document_sequences"), 13);
}

#[actix_web::test]
async fn work_after_a_checkpoint_is_the_same_callers() {
    let app = TestApp::new().await;
    let other = app.add_team("second");
    let sku = insert_sku(&app, "OTHER");
    let seen = app.state().tx(Some(other), |tx| {
        tx.checkpoint()?;
        let team_id = tx.team_id()?;
        let rows: i64 = firstout_backend::infrastructure::db::schema::skus::table
            .count()
            .get_result(&mut **tx)?;
        allocate(tx, DocumentType::Quote)?;
        Ok((team_id, rows))
    });
    assert_eq!(
        seen.unwrap(),
        (other, 0),
        "row-level security still hides {sku}"
    );

    // The trigger that guards kit snapshots reads a setting that ended with the old transaction.
    let setting = app.tx(|tx| {
        tx.checkpoint()?;
        Ok(diesel::select(diesel::dsl::sql::<diesel::sql_types::Text>(
            "current_setting('firstout.kit_snapshot_writer')",
        ))
        .get_result::<String>(&mut **tx)?)
    });
    assert_eq!(setting, "1");

    // Inside a step that may still be undone nothing is committed.
    let undone = attempt(&app, |tx| {
        tx.savepoint(team_settings::get_or_create)?;
        Err::<(), _>(Error::validation("no"))
    });
    assert!(undone.is_err());
    assert!(app.rows("SELECT id FROM team_settings", &[]).is_empty());
}

// Stock.

#[actix_web::test]
async fn test_catalogue_size_cost_lookup_uses_one_id_array() {
    let app = TestApp::new().await;
    let sku = insert_sku(&app, "LIGHT-0");
    put_on_hand(&app, &sku.to_string(), "Bedfordview", "1.5", "60");
    put_on_hand(&app, &sku.to_string(), "Kramerville", "2.5", "61");
    let expected = app.tx(|tx| Ok(location_stock::on_hand_cost_pairs(tx, &[sku])?));
    assert!(!expected[&sku].is_empty());
    let ids: Vec<Uuid> = (0..32768).map(Uuid::from_u128).chain([sku]).collect();
    let many = app.tx(|tx| Ok(location_stock::on_hand_cost_pairs(tx, &ids)?));
    assert_eq!(many, expected);
}

#[actix_web::test]
async fn stock_reads_agree_on_what_is_where() {
    let app = TestApp::new().await;
    let (sku, empty) = (insert_sku(&app, "A"), insert_sku(&app, "B"));
    put_on_hand(&app, &sku.to_string(), "Kramerville", "2.5", "61");
    put_on_hand(&app, &sku.to_string(), "Bedfordview", "1.5", "60");
    put_on_hand(&app, &empty.to_string(), "Bedfordview", "0", "5");
    let team = app.team_id();
    app.tx(|tx| {
        let levels = location_stock::list_levels(tx, team, None)?;
        let shown: Vec<_> = levels
            .iter()
            .map(|level| {
                (
                    level.sku_id,
                    level.location_name.as_str(),
                    level.on_hand.to_string(),
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                (sku, "Bedfordview", "1.5000".into()),
                (sku, "Kramerville", "2.5000".into())
            ]
        );
        assert_eq!(location_stock::list_levels(tx, team, Some(sku))?, levels);
        assert_eq!(location_stock::list_levels(tx, team, Some(empty))?, []);

        let totals = location_stock::catalogue_on_hand(tx, team, None)?;
        assert_eq!(totals, [(sku, d("4"))].into());
        assert!(location_stock::catalogue_on_hand(tx, team, Some(&[]))?.is_empty());
        let places = location_stock::on_hand_locations(tx, team, Some(&[sku, empty]))?;
        let names: Vec<_> = places[&sku]
            .iter()
            .map(|(_, name, _)| name.as_str())
            .collect();
        assert_eq!(
            (places.len(), names),
            (1, vec!["Bedfordview", "Kramerville"])
        );

        assert_eq!(location_stock::list_by_sku(tx, sku)?.len(), 2);
        assert_eq!(location_stock::list_by_sku(tx, empty)?.len(), 0);
        assert_eq!(location_stock::list_with_on_hand(tx)?.len(), 2);
        let bedfordview = levels[0].location_id;
        assert_eq!(location_stock::list_by_location(tx, bedfordview)?.len(), 2);
        assert_eq!(location_stock::list_for_skus(tx, &[empty])?.len(), 1);
        assert!(location_stock::list_for_skus(tx, &[])?.is_empty());
        let row = location_stock::lock_for_movement(tx, sku, bedfordview)?.unwrap();
        assert_eq!(
            Some(row),
            location_stock::by_sku_and_location(tx, sku, bedfordview)?
        );
        assert!(location_stock::lock_for_movement(tx, sku, Uuid::new_v4())?.is_none());
        assert!(location_stock::on_order(tx, sku)?.is_none());
        assert!(location_stock::list_on_order(tx)?.is_empty());
        Ok(())
    });
}

// SKUs.

#[actix_web::test]
async fn sku_lists_search_and_filter() {
    let app = TestApp::new().await;
    let (sofa, percent, archived) = (
        insert_sku(&app, "SOFA-1"),
        insert_sku(&app, "50%_OFF"),
        insert_sku(&app, "OLD"),
    );
    let gallery = "UPDATE skus SET category = 'Sofas', gallery_photo_keys = ARRAY['1.jpg', '2.jpg', '3.jpg'] WHERE id = $1::uuid";
    app.sql(gallery, &[&sofa.to_string()]);
    app.sql(
        "UPDATE skus SET is_archived = true WHERE id = $1::uuid",
        &[&archived.to_string()],
    );
    let team = app.team_id();
    let list = |filter: SkuFilter| {
        let found = app.tx(|tx| Ok(sku_rows::list_all(tx, team, &filter)?));
        found.into_iter().map(|sku| sku.id).collect::<Vec<_>>()
    };
    assert_eq!(list(SkuFilter::default()), [percent, sofa]);
    let of = |lifecycle| SkuFilter {
        lifecycle,
        ..SkuFilter::default()
    };
    assert_eq!(list(of(Lifecycle::Archived)), [archived]);
    assert_eq!(list(of(Lifecycle::All)), [percent, archived, sofa]);
    let search = |q: &str| SkuFilter {
        q: Some(q.into()),
        ..SkuFilter::default()
    };
    assert_eq!(list(search("%_")), [percent], "wildcards match themselves");
    assert_eq!(list(search("sofa-1-bar")), [sofa]);
    assert_eq!(list(search("")), [percent, sofa]);
    let category = Some("sOFAS".into());
    assert_eq!(
        list(SkuFilter {
            category,
            ..SkuFilter::default()
        }),
        [sofa]
    );
    let preferred_supplier_id = Some(Uuid::new_v4());
    assert!(
        list(SkuFilter {
            preferred_supplier_id,
            ..SkuFilter::default()
        })
        .is_empty()
    );

    app.tx(|tx| {
        let found = sku_rows::by_id(tx, team, sofa)?.unwrap();
        let keys = ["1.jpg", "2.jpg", "3.jpg"].map(String::from).to_vec();
        assert_eq!(found.gallery_photo_keys, Some(keys));
        assert!(found.assert_sellable().is_ok());
        assert_eq!(sku_rows::by_id(tx, Uuid::new_v4(), sofa)?, None);
        let both = sku_rows::list_by_ids(tx, team, &[sofa, archived, Uuid::new_v4()])?;
        assert_eq!(both.len(), 2);
        let mut refused = sku_rows::by_id(tx, team, archived)?.unwrap();
        let reason = |sku: &firstout_backend::domain::skus::Sku| {
            sku.assert_sellable().unwrap_err().to_string()
        };
        assert_eq!(
            reason(&refused),
            "Restore SKU OLD before adding it to new business"
        );
        (refused.is_archived, refused.is_sellable) = (false, false);
        assert_eq!(reason(&refused), "SKU OLD is not available for new sales");
        Ok(())
    });
}

#[actix_web::test]
async fn locking_skus_waits_for_the_other_change_and_reads_it() {
    let app = TestApp::new().await;
    let sku = insert_sku(&app, "LOCKED");
    let (state, team) = (app.state(), app.team_id());
    let (held, waiting) = (Barrier::new(2), Barrier::new(2));
    let name = thread::scope(|scope| {
        scope.spawn(|| {
            state.tx(Some(team), |tx| {
                // No IDs: the business's row alone holds back everyone else.
                assert!(skus::lock(tx, &[])?.is_empty());
                held.wait();
                waiting.wait();
                thread::sleep(std::time::Duration::from_millis(200));
                diesel::sql_query("UPDATE skus SET name = 'Renamed'").execute(&mut **tx)?;
                Ok(())
            })
        });
        held.wait();
        waiting.wait();
        state.tx(Some(team), |tx| Ok(skus::lock(tx, &[sku])?.remove(0).name))
    });
    assert_eq!(name.unwrap(), "Renamed");
}

// Customers and suppliers.

#[actix_web::test]
async fn archived_parties_take_no_new_business() {
    let app = TestApp::new().await;
    let add = |table: &str, archived: &str| {
        let id = Uuid::new_v4();
        app.sql(
            &format!(
                "INSERT INTO {table} (id, name, is_archived, created_at, updated_at)
                 VALUES ($1::uuid, $1, $2::boolean, now(), now())"
            ),
            &[&id.to_string(), archived],
        );
        id
    };
    let customer = |id| attempt(&app, |tx| require_active_customer(tx, id)).map(|found| found.id);
    let supplier = |id| attempt(&app, |tx| require_active_supplier(tx, id)).map(|found| found.id);
    let active = (add("customers", "false"), add("suppliers", "false"));
    assert_eq!(customer(active.0).unwrap(), active.0);
    assert_eq!(supplier(active.1).unwrap(), active.1);

    let refusal = customer(add("customers", "true")).unwrap_err();
    assert!(
        refusal.is(Kind::Validation) && refusal.to_string().starts_with("Customer is archived.")
    );
    let refusal = supplier(add("suppliers", "true")).unwrap_err();
    assert_eq!(
        refusal.to_string(),
        "Supplier is archived. Restore this supplier before creating new transactions or assignments."
    );
    assert_eq!(
        customer(Uuid::new_v4()).unwrap_err().to_string(),
        "Customer not found"
    );
    assert_eq!(
        supplier(Uuid::new_v4()).unwrap_err().to_string(),
        "Supplier not found"
    );
}

// Overdue invoices.

#[actix_web::test]
async fn overdue_invoices_owe_money_past_their_date() {
    let app = TestApp::new().await;
    let customer = app.value("SELECT to_jsonb(id) AS value FROM customers LIMIT 1", &[]);
    let invoice = |number: &str,
                   issued: &str,
                   due: &str,
                   paid: &str,
                   credited: &str,
                   archive: &str| {
        app.sql(
            "INSERT INTO tax_invoices (id, invoice_number, customer_id, issue_date, due_date, subtotal_ex_vat,
                 vat_amount, total_inc_vat, amount_paid, amount_credited, is_archive, created_at, updated_at)
             VALUES (gen_random_uuid(), $1, $2::uuid, $3::date, NULLIF($4, '')::date, 100, 0, 100.0049,
                 $5::numeric, $6::numeric, $7::boolean, now(), now())",
            &[number, customer.as_str().unwrap(), issued, due, paid, credited, archive],
        );
    };
    invoice(
        "due-yesterday",
        "2026-09-01",
        "2026-09-13",
        "0",
        "0",
        "false",
    );
    invoice("due-today", "2026-09-01", "2026-09-14", "0", "0", "false");
    invoice("old-31-days", "2026-08-14", "", "0", "0", "false");
    invoice("old-30-days", "2026-08-15", "", "0", "0", "false");
    invoice("settled", "2026-01-01", "2026-01-02", "60", "40", "false");
    invoice("imported", "2026-01-01", "2026-01-02", "0", "0", "true");
    let overdue: Vec<String> = app.tx(|tx| {
        Ok(tax_invoices::table
            .filter(invoice_overdue("2026-09-14".parse().unwrap()))
            .order(tax_invoices::invoice_number)
            .select(tax_invoices::invoice_number)
            .load(&mut **tx)?)
    });
    assert_eq!(overdue, ["due-yesterday", "old-31-days"]);
}

// Signed selections.

#[actix_web::test]
async fn selections_are_bound_and_expire() {
    let secret = "synthetic-workspace-key-0123456789abcdef";
    let app =
        TestApp::with_config(|config| config.record_workspace_signing_key = secret.into()).await;
    let actor = Uuid::new_v4();
    let token = app.tx(|tx| {
        let payload = Map::from_iter([("ids".to_owned(), json!(["a", "b"]))]);
        record_tokens::issue(tx, "selection", "skus", actor, payload)
    });
    let read = |token: &str, kind: &str, resource: &str, actor| {
        attempt(&app, |tx| {
            record_tokens::read(tx, token, kind, resource, actor)
        })
    };
    let claims = read(&token, "selection", "skus", actor).unwrap();
    assert_eq!(claims["ids"], json!(["a", "b"]));
    assert_eq!(claims["tenant"], json!(app.team_id()));

    let kind = |result: Result<Map<String, Value>>| result.unwrap_err().kind().unwrap();
    assert_eq!(
        kind(read(&token, "preflight", "skus", actor)),
        Kind::Forbidden
    );
    assert_eq!(
        kind(read(&token, "selection", "bills", actor)),
        Kind::Forbidden
    );
    assert_eq!(
        kind(read(&token, "selection", "skus", Uuid::new_v4())),
        Kind::Forbidden
    );
    let other = app.add_team("second");
    let elsewhere = app.state().tx(Some(other), |tx| {
        record_tokens::read(tx, &token, "selection", "skus", actor)
    });
    assert_eq!(kind(elsewhere), Kind::Forbidden);

    let (signed, signature) = token.rsplit_once('.').unwrap();
    let swapped: String = signature.chars().rev().collect();
    for broken in [
        format!("{signed}.{swapped}"),
        format!("{signed}."),
        "nonsense".into(),
    ] {
        assert_eq!(
            kind(read(&broken, "selection", "skus", actor)),
            Kind::Conflict,
            "{broken}"
        );
    }
    app.fakes().clock.advance(TimeDelta::seconds(901));
    assert_eq!(
        kind(read(&token, "selection", "skus", actor)),
        Kind::Conflict
    );
}

/// Made with PyJWT by `record_workspace_tokens.issue_token`: selections from before the
/// cutover stay valid.
#[actix_web::test]
async fn a_selection_signed_by_the_python_is_read() {
    const TENANT: &str = "11111111-1111-4111-8111-111111111111";
    let secret = "synthetic-workspace-key-0123456789abcdef";
    let app =
        TestApp::with_config(|config| config.record_workspace_signing_key = secret.into()).await;
    app.fakes().clock.freeze("2026-01-31T10:00:00Z");
    let claims = app.state().tx(Some(TENANT.parse().unwrap()), |tx| {
        let actor = "22222222-2222-4222-8222-222222222222".parse().unwrap();
        record_tokens::read(tx, PYTHON_TOKEN, "selection", "skus", actor)
    });
    assert_eq!(claims.unwrap()["ids"], json!(["a"]));
}

const PYTHON_TOKEN: &str = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJpZHMiOlsiYSJdLCJraW5kIjoic2VsZWN0aW9uIiwicmVzb3VyY2UiOiJza3VzIiwiYWN0b3IiOiIyMjIyMjIyMi0yMjIyLTQyMjItODIyMi0yMjIyMjIyMjIyMjIiLCJ0ZW5hbnQiOiIxMTExMTExMS0xMTExLTQxMTEtODExMS0xMTExMTExMTExMTEiLCJleHAiOjE3Njk4NTQ1MDB9.dmA6JJ6kBr5TJCMnot9WP4QuaWCeU36eLNOC5Hy6sBQ";

#[actix_web::test]
async fn selections_need_a_signing_key() {
    let app = TestApp::with_config(|config| {
        config.record_workspace_signing_key.clear();
        config.jwt_secret = "short".into();
    })
    .await;
    let refused = attempt(&app, |tx| {
        record_tokens::issue(tx, "selection", "skus", Uuid::new_v4(), Map::new())
    });
    assert!(refused.unwrap_err().is(Kind::Unavailable));
}

// Stored files.

fn photo(width: u32, height: u32) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    DynamicImage::new_rgb8(width, height)
        .write_to(&mut out, ImageFormat::Jpeg)
        .unwrap();
    out.into_inner()
}

fn header<'a>(answer: &'a HttpResponse, name: &str) -> &'a str {
    answer.headers().get(name).unwrap().to_str().unwrap()
}

/// One request for a stored photo, without a route.
struct Photos {
    state: AppState,
    tenant: Uuid,
}

impl Photos {
    async fn get(&self, key: &str, size: Option<ImageSize>, etag: &str) -> Result<HttpResponse> {
        let req = TestRequest::default()
            .app_data(Data::new(self.state.clone()))
            .insert_header(("If-None-Match", etag))
            .to_http_request();
        let image = StoredImage {
            tenant: self.tenant,
            storage_key: Some(key.to_owned()),
            not_found: "SKU photo not found",
            size,
            immutable: etag.is_empty(),
        };
        stored_image(&req, image).await
    }
}

#[actix_web::test]
async fn photos_are_cached_and_small_copies_are_made_once() {
    let app = TestApp::new().await;
    let photos = Photos {
        state: app.state().clone(),
        tenant: app.team_id(),
    };
    let storage = &app.state().ports().storage;
    let original = photo(400, 200);
    let key = storage
        .save(app.team_id(), "skus/a.jpg", &original)
        .unwrap();

    let full = photos.get(&key, None, "").await.unwrap();
    assert_eq!(full.status(), StatusCode::OK);
    assert_eq!(header(&full, "content-type"), "image/jpeg");
    assert_eq!(
        header(&full, "cache-control"),
        "private, max-age=31536000, immutable"
    );
    assert_eq!(header(&full, "vary"), "Authorization");
    let etag = header(&full, "etag").to_owned();
    assert_eq!(to_bytes(full.into_body()).await.unwrap(), original);

    let same = photos
        .get(&key, None, &format!("\"x\", W/{etag}"))
        .await
        .unwrap();
    assert_eq!(same.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(header(&same, "cache-control"), "private, no-cache");
    assert_eq!(header(&same, "etag"), etag);

    let thumb = photos
        .get(&key, Some(ImageSize::Thumb), &etag)
        .await
        .unwrap();
    assert_eq!(thumb.status(), StatusCode::OK, "a copy has its own tag");
    assert_eq!(header(&thumb, "etag"), format!("{}-thumb\"", &etag[..33]));
    let thumb = to_bytes(thumb.into_body()).await.unwrap();
    let size = image::load_from_memory(&thumb).unwrap();
    assert_eq!((size.width(), size.height()), (160, 80));
    let writes = || {
        let calls = app.fakes().storage.calls();
        calls
            .iter()
            .filter(|call| call.starts_with("overwrite"))
            .count()
    };
    assert_eq!(writes(), 1);
    let again = photos.get(&key, Some(ImageSize::Thumb), "").await.unwrap();
    assert_eq!(to_bytes(again.into_body()).await.unwrap(), thumb);
    assert_eq!(writes(), 1, "the stored copy is served");

    // Half a copy, left by an interrupted write, is made again.
    let copy = storage
        .reference(app.team_id(), &copy_path(&key, ImageSize::Thumb))
        .unwrap();
    std::fs::write(&copy, &thumb[..100]).unwrap();
    let healed = photos.get(&key, Some(ImageSize::Thumb), "").await.unwrap();
    assert_eq!(to_bytes(healed.into_body()).await.unwrap(), thumb);
    let folder = std::path::Path::new(&copy)
        .parent()
        .unwrap()
        .read_dir()
        .unwrap();
    assert_eq!(folder.count(), 1, "no unfinished file stays behind");
}

#[actix_web::test]
async fn missing_and_broken_photos_say_so() {
    let app = TestApp::new().await;
    let photos = Photos {
        state: app.state().clone(),
        tenant: app.team_id(),
    };
    let storage = &app.state().ports().storage;
    let gone = storage.reference(app.team_id(), "skus/gone.jpg").unwrap();
    for (key, size) in [
        ("", None),
        (gone.as_str(), None),
        (gone.as_str(), Some(ImageSize::Card)),
    ] {
        let refusal = photos.get(key, size, "").await.unwrap_err();
        assert!(refusal.is(Kind::NotFound) && refusal.to_string() == "SKU photo not found");
    }
    let broken = storage
        .save(app.team_id(), "skus/broken.jpg", b"text")
        .unwrap();
    let answer = photos
        .get(&broken, Some(ImageSize::Card), "")
        .await
        .unwrap();
    assert_eq!(answer.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(header(&answer, "cache-control"), "no-store");
    let body: Value = serde_json::from_slice(&to_bytes(answer.into_body()).await.unwrap()).unwrap();
    assert_eq!(body, json!({"detail": "Stored photo could not be resized"}));
    let foreign = Photos {
        state: app.state().clone(),
        tenant: app.add_team("second"),
    };
    assert!(
        foreign
            .get(&broken, None, "")
            .await
            .unwrap_err()
            .kind()
            .is_none()
    );
}

#[actix_web::test]
async fn documents_download_under_their_name_and_type() {
    let app = TestApp::new().await;
    let team = app.team_id();
    let storage = &app.state().ports().storage;
    let req = TestRequest::default()
        .app_data(Data::new(app.state().clone()))
        .to_http_request();
    for (path, media_type) in [
        ("bills/a.PDF", "application/pdf"),
        ("bills/a.jpeg", "image/jpeg"),
        ("bills/a.png", "image/png"),
    ] {
        let key = storage.save(team, path, b"file").unwrap();
        let answer = stored_document(&req, team, Some(key), "März.pdf", "No file")
            .await
            .unwrap();
        assert_eq!(header(&answer, "content-type"), media_type);
        assert_eq!(
            header(&answer, "content-disposition"),
            "attachment; filename=\"M_rz.pdf\"; filename*=UTF-8''M%C3%A4rz.pdf"
        );
        assert_eq!(to_bytes(answer.into_body()).await.unwrap(), "file");
    }
    let missing = stored_document(&req, team, None, "a.pdf", "No file")
        .await
        .unwrap_err();
    assert_eq!(missing.to_string(), "No file");
}
