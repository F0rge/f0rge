//! Stock functions that no route of this lane reaches. Later lanes call them.

use std::{collections::HashMap, sync::Barrier, thread};

use chrono::TimeDelta;
use firstout_backend::{
    application::{
        Tx, stock_availability as availability,
        stock_movements::{add_on_order, put_in, set_on_hand, take_on_order, take_out},
        stocktakes,
    },
    domain::{
        cost_audit::{OrderLine, UnitCostAuditSource},
        error::{Error, Result},
        stock_movements::{Place, Reason},
        stock_reservations::{Holder, HolderKind},
        time::UtcTimestamp,
    },
};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    OWNER_EMAIL, TestApp,
    factories::{
        rows::insert,
        skus::insert_sku,
        stock::{average_cost, put_on_hand},
    },
};

fn d(value: &str) -> Decimal {
    value.parse().unwrap()
}

fn location(app: &TestApp, name: &str) -> Uuid {
    let query = "SELECT to_jsonb(id) AS value FROM locations WHERE name = $1";
    app.value(query, &[name]).as_str().unwrap().parse().unwrap()
}

fn attempt<T>(app: &TestApp, work: impl FnOnce(&mut Tx<'_>) -> Result<T>) -> Result<T> {
    app.state().tx(Some(app.team_id()), work)
}

fn refusal<T: std::fmt::Debug>(result: Result<T>) -> String {
    result.unwrap_err().to_string()
}

/// On hand at the location and the sum of its bins: always the same.
fn on_hand(app: &TestApp, sku_id: Uuid, location_id: Uuid) -> Value {
    let both = app.value(
        "SELECT jsonb_build_array(
             (SELECT on_hand::text FROM location_stock WHERE sku_id = $1::uuid AND location_id = $2::uuid),
             (SELECT sum(s.on_hand)::text FROM bin_stock s JOIN location_bins b ON b.id = s.bin_id
              WHERE s.sku_id = $1::uuid AND b.location_id = $2::uuid)) AS value",
        &[&sku_id.to_string(), &location_id.to_string()],
    );
    assert_eq!(both[0], both[1]);
    both[0].clone()
}

#[actix_web::test]
async fn movements_keep_bins_totals_costs_and_history_together() {
    let app = TestApp::new().await;
    let (sku, place_id) = (insert_sku(&app, "MOVE"), location(&app, "Kramerville"));
    let place = Place::new(sku, place_id);
    let user = app.person(OWNER_EMAIL);
    let reason = |note| Reason::new(user, UnitCostAuditSource::Import, note);

    let refused = attempt(&app, |tx| {
        set_on_hand(tx, place, d("2"), None, &reason("new"))
    });
    assert_eq!(refusal(refused), "unit cost required to increase stock");
    app.tx(|tx| set_on_hand(tx, place, d("2"), Some(d("10")), &reason("set")));
    app.tx(|tx| set_on_hand(tx, place, d("2"), Some(d("99")), &reason("same")));
    // An increase without a cost costs what the rest does.
    app.tx(|tx| set_on_hand(tx, place, d("3.5"), None, &reason("more")));
    app.tx(|tx| set_on_hand(tx, place, d("1"), None, &reason("less")));
    assert_eq!(on_hand(&app, sku, place_id), "1.0000");
    let refused = attempt(&app, |tx| {
        set_on_hand(tx, place, d("-1"), None, &reason(""))
    });
    assert_eq!(refusal(refused), "On-hand quantity must be nonnegative");

    // Without a person or on request there is no history.
    let seed = Reason::new(None, UnitCostAuditSource::Import, "seed");
    app.tx(|tx| put_in(tx, place, d("1"), Some(d("20")), &seed));
    app.tx(|tx| {
        put_in(
            tx,
            place,
            d("2"),
            Some(d("15")),
            &reason("quiet").unaudited(),
        )
    });
    assert_eq!(
        average_cost(&app, &sku.to_string(), &place_id.to_string()),
        "15.0000"
    );
    let taken = app.tx(|tx| take_out(tx, place, d("0.5"), &reason("sold")));
    assert_eq!((taken.qty, taken.unit_cost_zar), (d("0.5"), Some(d("15"))));
    let notes = app.value(
        "SELECT jsonb_agg(note ORDER BY created_at) AS value FROM unit_cost_audit",
        &[],
    );
    assert_eq!(notes, json!(["set", "more", "less", "sold"]));

    for (qty, message) in [
        ("0", "quantity must be positive"),
        ("-1", "quantity must be positive"),
        ("0.00001", "Quantity must be finite"),
    ] {
        let added = attempt(&app, |tx| put_in(tx, place, d(qty), None, &seed));
        assert!(refusal(added).contains(message), "{qty}");
        let taken = attempt(&app, |tx| take_out(tx, place, d(qty), &seed));
        assert!(refusal(taken).contains(message), "{qty}");
    }
    let too_much = attempt(&app, |tx| take_out(tx, place, d("3.5001"), &seed));
    assert_eq!(refusal(too_much), "Insufficient on-hand quantity");

    // One bin only, even when the location has enough.
    let bin =
        json!({"location_id": place_id, "code": "A-01-1", "row_code": "A", "bay": 1, "level": 1});
    let bin: Uuid = insert(&app, "location_bins", bin).parse().unwrap();
    let in_bin = place.in_bin(Some(bin));
    let empty = attempt(&app, |tx| take_out(tx, in_bin, d("1"), &seed));
    assert_eq!(refusal(empty), "Insufficient on-hand quantity");
    app.tx(|tx| put_in(tx, in_bin, d("1"), None, &seed));
    assert_eq!(on_hand(&app, sku, place_id), "4.5000");
    // Stock of unknown cost makes the whole average unknown.
    assert_eq!(
        average_cost(&app, &sku.to_string(), &place_id.to_string()),
        Value::Null
    );
    let elsewhere = Place::new(sku, location(&app, "Bedfordview")).in_bin(Some(bin));
    let wrong = attempt(&app, |tx| put_in(tx, elsewhere, d("1"), None, &seed));
    assert_eq!(refusal(wrong), "Bin not found");
    app.sql(
        "UPDATE location_bins SET is_archived = true WHERE id = $1::uuid",
        &[&bin.to_string()],
    );
    let closed = attempt(&app, |tx| put_in(tx, in_bin, d("1"), None, &seed));
    assert_eq!(refusal(closed), "Cannot receive into archived bin");
    let out = app.tx(|tx| take_out(tx, in_bin, d("1"), &seed));
    assert_eq!(refusal(out.total_zar()), "unit cost required");
}

/// `stock_bin_allocation::test_multibin_...` proves the same through adjustments, which a
/// later lane ports.
#[actix_web::test]
async fn movements_of_one_sku_wait_for_each_other_and_undo_together() {
    let app = TestApp::new().await;
    let sku = insert_sku(&app, "RACE");
    let place_id = location(&app, "Kramerville");
    let place = Place::new(sku, place_id);
    let reason = Reason::new(None, UnitCostAuditSource::Till, "race");
    // Nothing is there yet, so there is no row to lock: both first receipts must count.
    let (state, team) = (app.state(), app.team_id());
    let both = |work: &(dyn Fn(&mut Tx<'_>) -> Result<()> + Sync)| {
        let start = Barrier::new(2);
        let one = || {
            state.tx(Some(team), |tx| {
                start.wait();
                work(tx)
            })
        };
        thread::scope(|scope| [scope.spawn(one), scope.spawn(one)].map(|one| one.join().unwrap()))
    };
    let received = both(&|tx| put_in(tx, place, d("2"), Some(d("40")), &reason));
    assert!(received.iter().all(Result::is_ok), "{received:?}");
    assert_eq!(on_hand(&app, sku, place_id), "4.0000");

    let twice = attempt(&app, |tx| {
        take_out(tx, place, d("3"), &reason)?;
        take_out(tx, place, d("2"), &reason)
    });
    assert_eq!(refusal(twice), "Insufficient on-hand quantity");
    assert_eq!(on_hand(&app, sku, place_id), "4.0000");

    let taken = both(&|tx| take_out(tx, place, d("3"), &reason).map(|_| ()));
    assert_eq!(taken.iter().filter(|one| one.is_ok()).count(), 1);
    assert_eq!(on_hand(&app, sku, place_id), "1.0000");
}

#[actix_web::test]
async fn a_cost_names_the_order_line_it_came_from() {
    let app = TestApp::new().await;
    let (sku, place_id) = (insert_sku(&app, "PO"), location(&app, "Kramerville"));
    let user = app.person(OWNER_EMAIL);
    let line = OrderLine {
        po_id: Uuid::new_v4(),
        po_line_id: Uuid::new_v4(),
    };
    let order = attempt(&app, |tx| {
        let reason = Reason::new(user, UnitCostAuditSource::Receive, "PO").for_order_line(line);
        put_in(tx, Place::new(sku, place_id), d("1"), Some(d("5")), &reason)
    });
    // The order does not exist, so the database refuses the entry that names it.
    assert!(matches!(order, Err(Error::Internal(_))));
}

#[actix_web::test]
async fn units_on_order_come_and_go() {
    let app = TestApp::new().await;
    let sku = insert_sku(&app, "ORDERED");
    let missing = attempt(&app, |tx| take_on_order(tx, sku, d("1")));
    assert_eq!(refusal(missing), "SKU stock record not found");
    app.tx(|tx| add_on_order(tx, sku, d("2.5")));
    app.tx(|tx| add_on_order(tx, sku, d("1")));
    app.tx(|tx| take_on_order(tx, sku, d("3")));
    let left = app.value(
        "SELECT to_jsonb(on_order::text) AS value FROM sku_stock",
        &[],
    );
    assert_eq!(left, "0.5000");
    let short = attempt(&app, |tx| take_on_order(tx, sku, d("1")));
    assert_eq!(refusal(short), "On-order quantity insufficient");
}

#[actix_web::test]
async fn a_count_under_way_holds_the_location() {
    let app = TestApp::new().await;
    insert_sku(&app, "COUNTED");
    let owner = app.owner().await;
    let place = location(&app, "Kramerville");
    app.tx(|tx| stocktakes::assert_location_unlocked(tx, place));
    owner
        .post("/api/v1/stocktakes", json!({"location_id": place}))
        .await
        .expect(201);
    let locked = attempt(&app, |tx| stocktakes::assert_location_unlocked(tx, place));
    assert_eq!(refusal(locked), "Location is locked for stocktake");
    let unknown = attempt(&app, |tx| {
        stocktakes::assert_location_unlocked(tx, Uuid::new_v4())
    });
    assert_eq!(refusal(unknown), "Location not found");
}

#[actix_web::test]
async fn reservations_count_against_everyone_else() {
    let app = TestApp::new().await;
    let (sofa, chair) = (insert_sku(&app, "SOFA"), insert_sku(&app, "CHAIR"));
    put_on_hand(&app, &sofa.to_string(), "Kramerville", "2.75", "10");
    put_on_hand(&app, &sofa.to_string(), "Bedfordview", "1", "10");
    put_on_hand(&app, &chair.to_string(), "Bedfordview", "1", "10");
    let shop = location(&app, "Bedfordview");
    let now = UtcTimestamp("2026-12-19T08:00:00Z".parse().unwrap());
    let later = |hours| Some(UtcTimestamp(now.0 + TimeDelta::hours(hours)));
    let (mine, theirs) = (
        Holder::basket(Uuid::new_v4()),
        Holder::basket(Uuid::new_v4()),
    );
    let reserve = |holder: Holder, wanted: &[(Uuid, i32)], expires_at| {
        let wanted: HashMap<Uuid, i32> = wanted.iter().copied().collect();
        app.tx(|tx| availability::reserve(tx, holder, shop, &wanted, expires_at, now))
    };
    let available =
        |except| app.tx(|tx| availability::company_available(tx, &[sofa, chair], now, except));

    assert_eq!(reserve(theirs, &[(sofa, 2)], later(3)), Ok(()));
    assert_eq!(available(None)[&sofa], d("1.75"));
    assert_eq!(available(Some(theirs))[&sofa], d("3.75"));

    // Nothing is written when one of the units is missing.
    let refused = reserve(mine, &[(sofa, 2), (chair, 1)], later(3)).unwrap_err();
    assert_eq!((refused.sku_id, refused.available), (sofa, 1));
    let blocking = refused.blocking.unwrap();
    assert_eq!(blocking.location_name, "Bedfordview");
    assert_eq!(
        (blocking.holder_kind, blocking.expires_at),
        (HolderKind::Basket, later(3))
    );
    assert_eq!(available(None)[&chair], d("1"));

    // Wanted is the whole list: the chair goes, the sofa stays.
    assert_eq!(reserve(mine, &[(sofa, 1), (chair, 1)], later(1)), Ok(()));
    assert_eq!(reserve(mine, &[(sofa, 1)], None), Ok(()));
    assert_eq!(
        available(None),
        HashMap::from([(sofa, d("0.75")), (chair, d("1"))])
    );
    let seen = app.tx(|tx| availability::others_at_till(tx, now, Some(mine.id)));
    assert_eq!(seen.len(), 1);
    assert_eq!((seen[0].sku_id, seen[0].reserved_by_others), (sofa, 2));
    let all = app.tx(|tx| availability::others_at_till(tx, now, None));
    assert_eq!(all[0].reserved_by_others, 3);
    // The one that ends comes before the one that never does.
    assert_eq!(all[0].blocking.as_ref().unwrap().expires_at, later(3));

    let sale = Holder::held_sale(Uuid::new_v4());
    assert!(app.tx(|tx| availability::hand_over(tx, mine, sale, later(2))));
    assert!(!app.tx(|tx| availability::hand_over(tx, mine, sale, later(2))));
    assert_eq!(available(Some(sale))[&sofa], d("1.75"));

    // An expired reservation stops counting at once, and prune removes it.
    let after = UtcTimestamp(later(2).unwrap().0);
    let open = app.tx(|tx| availability::company_available(tx, &[sofa], after, None));
    assert_eq!(open[&sofa], d("1.75"));
    app.tx(|tx| availability::prune(tx, after));
    app.tx(|tx| availability::release(tx, HolderKind::Basket, &[theirs.id]));
    app.tx(|tx| availability::release(tx, HolderKind::Invoice, &[]));
    assert!(
        app.rows("SELECT id FROM stock_reservations", &[])
            .is_empty()
    );

    assert_eq!(app.tx(availability::hold_time), TimeDelta::hours(3));
}

#[actix_web::test]
async fn an_unchanged_reservation_is_not_written() {
    let app = TestApp::new().await;
    let sku = insert_sku(&app, "SAME");
    put_on_hand(&app, &sku.to_string(), "Bedfordview", "5", "10");
    let shop = location(&app, "Bedfordview");
    let now = UtcTimestamp("2026-12-19T08:00:00Z".parse().unwrap());
    let holder = Holder::invoice(Uuid::new_v4());
    let changed_at = |quantity| {
        let wanted = HashMap::from([(sku, quantity)]);
        let done = app.tx(|tx| availability::reserve(tx, holder, shop, &wanted, None, now));
        assert_eq!(done, Ok(()));
        app.value(
            "SELECT to_jsonb(changed_at) AS value FROM stock_reservation_changes",
            &[],
        )
    };
    // The shop feed sends a SKU again whenever this moves.
    let first = changed_at(2);
    assert_eq!(changed_at(2), first);
    assert_ne!(changed_at(1), first);
}

/// Compared with the Python through the bridge: `test_refusals.py` checks the numbers only.
#[actix_web::test]
async fn a_corrected_cost_is_answered_as_it_was_sent() {
    let app = TestApp::new().await;
    let sku = insert_sku(&app, "COST");
    put_on_hand(&app, &sku.to_string(), "Kramerville", "1", "100");
    let owner = app.owner().await;
    let body = json!({"location_id": location(&app, "Kramerville"), "unit_cost_zar": "1.23456"});
    let path = format!("/api/v1/skus/{sku}");
    let answer = owner.patch(&format!("{path}/unit-cost"), body).await;
    let answer = answer.expect(200);
    assert_eq!(answer["old_cost_zar"], "100.0000");
    assert_eq!(answer["new_cost_zar"], "1.23456");
    let written = answer["created_at"].as_str().unwrap();
    assert!(!written.ends_with('Z'), "{written}");
    let history = owner.get(&format!("{path}/cost-audit")).await.expect(200);
    assert_eq!(history[0]["new_cost_zar"], "1.2346");
    assert_eq!(history[0]["created_at"], format!("{written}Z"));
}

/// The Python's own behaviour, seen through the bridge.
#[actix_web::test]
async fn restoring_a_material_under_a_new_name_trips_over_its_old_one() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let gone = json!({"name": "Walnut", "family": "wood", "is_archived": true});
    let gone = insert(&app, "materials", gone);
    let body = json!({"name": "Walnut", "family": "wood"});
    owner.post("/api/v1/materials", body).await.expect(201);
    let path = format!("/api/v1/materials/{gone}");
    let both = json!({"name": "Old walnut", "is_archived": false});
    assert_eq!(owner.patch(&path, both).await.status(), 500);
    let renamed = json!({"name": "Old walnut"});
    owner.patch(&path, renamed).await.expect(200);
    owner
        .patch(&path, json!({"is_archived": false}))
        .await
        .expect(200);
}
