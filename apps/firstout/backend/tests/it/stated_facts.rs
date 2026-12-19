//! Facts a response states so that no client derives them again.
//!
//! Python builds the response models by hand. Here the same records are rows and the routes
//! that answer with those models show them.

use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, TestApp,
    factories::{
        record_workspace::query,
        rows::insert,
        skus::{id, insert_sku, put_bom, sku},
        stock::put_on_hand,
        workspace_data::{add_rows, add_unchecked_rows, merged},
        workspace_rules::revision,
    },
    row,
};

/// One line of a pick: a new SKU, how many are needed, and what each place gives.
struct Line<'a> {
    our_ref: &'a str,
    needed: i64,
    allocated: &'a [(&'a str, i64)],
}

fn line<'a>(our_ref: &'a str, needed: i64, allocated: &'a [(&'a str, i64)]) -> Line<'a> {
    Line {
        our_ref,
        needed,
        allocated,
    }
}

const HERE: &str = "Kramerville";
const THERE: &str = "Bedfordview";

struct Picks {
    app: TestApp,
    owner: Client,
    kit: String,
}

impl Picks {
    async fn new() -> Self {
        let app = TestApp::new().await;
        // Production refuses a kit without a quantity. The flag has an answer for it.
        app.sql("ALTER TABLE picks DROP CONSTRAINT ck_picks_kit_header", &[]);
        let kit = insert_sku(&app, "KIT").to_string();
        Self {
            owner: app.owner().await,
            kit,
            app,
        }
    }

    /// Python's `_pick`: a staged till pick of two kits, with other fields on top.
    async fn pick(&self, fields: Value, lines: &[Line<'_>]) -> Value {
        let pick = json!({
            "number": format!("PICK-{}", Uuid::new_v4()),
            "source_type": "till",
            "kit_sku_id": self.kit,
            "kit_qty": 2,
            "status": "staged",
        });
        let pick = merged(pick, &fields);
        // Without foreign keys: an invoice is only a number here.
        let pick_id = add_unchecked_rows(&self.app, "picks", vec![pick]).remove(0);
        for line in lines {
            let sku_id = insert_sku(&self.app, line.our_ref);
            let row = json!({"pick_id": pick_id, "sku_id": sku_id, "qty_needed": line.needed});
            let line_id = insert(&self.app, "pick_lines", row);
            for (place, qty) in line.allocated {
                let place = self.app.value(
                    "SELECT to_jsonb(id) AS value FROM locations WHERE name = $1",
                    &[place],
                );
                let row = json!({"pick_line_id": line_id, "location_id": place, "qty": qty});
                insert(&self.app, "pick_allocations", row);
            }
        }
        let path = format!("/api/v1/picks/{pick_id}");
        self.owner.get(&path).await.expect(200)
    }
}

fn no_kit() -> Value {
    json!({"kit_sku_id": null, "kit_qty": null})
}

#[actix_web::test]
async fn test_pick_is_for_its_kit() {
    let picks = Picks::new().await;
    let fields = json!({"number": "PICK-0001"});
    let body = picks.pick(fields, &[line("LEG", 8, &[(HERE, 8)])]).await;
    assert_eq!(body["pick_number"], "PICK-0001");
    assert_eq!(body["sku_id"], picks.kit);
    assert_eq!(body["sku_our_ref"], "KIT");
    assert_eq!(body["sku_name"], "Item KIT");
    assert_eq!(body["qty"], 2);
}

#[actix_web::test]
async fn test_pick_without_a_kit_is_for_its_first_line() {
    let picks = Picks::new().await;
    let lines = [line("SOFA", 3, &[(HERE, 3)]), line("LAMP", 5, &[(HERE, 5)])];
    let body = picks.pick(no_kit(), &lines).await;
    let first = &body["lines"][0];
    assert_eq!(first["sku_our_ref"], "SOFA");
    assert_eq!(body["sku_id"], first["sku_id"]);
    assert_eq!(body["sku_our_ref"], "SOFA");
    assert_eq!(body["sku_name"], "Item SOFA");
    assert_eq!(body["qty"], 3);
}

#[actix_web::test]
async fn test_pick_with_neither_kit_nor_lines_is_blank() {
    let picks = Picks::new().await;
    let body = picks.pick(no_kit(), &[]).await;
    assert_eq!(body["sku_id"], "");
    assert_eq!(body["sku_our_ref"], "");
    assert_eq!(body["sku_name"], "");
    assert_eq!(body["qty"], 0);
    assert_eq!(body["listed_allocations_short"], false);
}

#[actix_web::test]
async fn test_pick_is_short_when_the_listed_allocations_do_not_cover_a_line() {
    let picks = Picks::new().await;
    let short = async |lines: &[Line<'_>]| {
        let body = picks.pick(json!({}), lines).await;
        body["listed_allocations_short"].as_bool().unwrap()
    };
    let leg = [(HERE, 6), (THERE, 2)];
    assert!(!short(&[line("LEG-1", 8, &leg), line("TOP-1", 2, &[(HERE, 2)])]).await);
    assert!(short(&[line("LEG-2", 8, &leg), line("TOP-2", 2, &[(HERE, 1)])]).await);
    assert!(short(&[line("LEG-3", 1, &[])]).await);
    // Allocated from an archived location: not listed, so short, though the line is not.
    let old = json!({"name": "Old store", "type": "warehouse", "is_archived": true});
    insert(&picks.app, "locations", old);
    let lines = [line("LEG-4", 2, &[("Old store", 2)])];
    let archived = picks.pick(json!({}), &lines).await;
    assert_eq!(archived["lines"][0]["qty_short"], 0);
    assert_eq!(archived["listed_allocations_short"], true);
}

#[actix_web::test]
async fn test_pick_preview_is_short_when_any_line_is() {
    for (legs, tops, expected) in [(6, 2, true), (8, 1, true), (8, 2, false)] {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let leg = sku("LEG").create(&owner).await;
        let top = sku("TOP").create(&owner).await;
        let kit = sku("KIT").create(&owner).await;
        put_bom(&owner, id(&kit), &[(id(&leg), 4), (id(&top), 1)]).await;
        put_on_hand(&app, id(&leg), HERE, &legs.to_string(), "1.00");
        put_on_hand(&app, id(&top), HERE, &tops.to_string(), "1.00");
        let body = json!({"sku_id": kit["id"], "qty": 2});
        let preview = owner.post("/api/v1/picks/preview", body).await.expect(200);
        let shorts = ["LEG", "TOP"]
            .map(|our_ref| row(&preview["lines"], "sku_our_ref", our_ref)["qty_short"].clone());
        assert_eq!(shorts, [json!(8 - legs), json!(2 - tops)]);
        assert_eq!(
            preview["has_short_line"], expected,
            "{legs} legs, {tops} tops"
        );
    }
}

#[actix_web::test]
async fn test_confirmed_till_kit_pick_is_an_open_commitment() {
    let picks = Picks::new().await;
    for (status, confirmed) in [
        ("draft", false),
        ("confirmed", true),
        ("picking", true),
        ("staged", true),
        ("cancelled", false),
    ] {
        let body = picks.pick(json!({"status": status}), &[]).await;
        assert_eq!(body["status"], status);
        assert_eq!(body["is_till_commitment"], confirmed, "{status}");
    }
}

#[actix_web::test]
async fn test_other_picks_are_not_till_commitments() {
    let picks = Picks::new().await;
    for fields in [
        json!({"invoice_id": Uuid::new_v4()}),
        json!({"source_type": "sales_order"}),
        json!({"source_type": "invoice"}),
        json!({"source_type": "layby"}),
        json!({"kit_sku_id": null}),
        json!({"kit_qty": null}),
        json!({"kit_qty": 0}),
    ] {
        let body = picks.pick(fields.clone(), &[]).await;
        for (field, value) in fields.as_object().unwrap() {
            assert_eq!(&body[field], value, "{field}");
        }
        assert_eq!(body["is_till_commitment"], false, "{fields}");
    }
}

/// Python's `_order`: each line is (has a SKU, quantity, cartons per unit).
async fn order(
    app: &TestApp,
    owner: &Client,
    po_number: &str,
    lines: &[(bool, &str, i64)],
) -> Value {
    let supplier = insert(
        app,
        "suppliers",
        json!({"name": format!("Factory of {po_number}")}),
    );
    let order = json!({
        "po_number": po_number,
        "supplier_id": supplier,
        "status": "landed",
    });
    let order_id = insert(app, "purchase_orders", order);
    let mut rows = Vec::new();
    for (index, (has_sku, qty, cartons)) in lines.iter().enumerate() {
        let sku_id = has_sku.then(|| insert_sku(app, &format!("{po_number}-{index}")));
        if let Some(sku_id) = sku_id {
            app.sql(
                "UPDATE skus SET carton_count = $2::int WHERE id = $1::uuid",
                &[&sku_id.to_string(), &cartons.to_string()],
            );
        }
        rows.push(json!({
            "po_id": order_id,
            "sku_id": sku_id,
            "qty": qty,
            "description": "Line",
            "created_at": format!("2026-11-15T09:00:0{index}"),
        }));
    }
    if !rows.is_empty() {
        add_rows(app, "po_lines", rows);
    }
    let path = format!("/api/v1/purchase-orders/{order_id}");
    owner.get(&path).await.expect(200)
}

fn totals(body: &Value) -> (f64, f64) {
    let total = |field: &str| body[field].as_f64().unwrap();
    (total("expected_cartons"), total("sellable_qty"))
}

/// Python's second line has no carton count: a SKU always has one now, so it has 1, which is
/// what a missing count stood for.
#[actix_web::test]
async fn test_purchase_order_counts_units_and_cartons_of_lines_with_a_sku() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let lines = [(true, "4", 3), (true, "2", 1), (false, "9", 5)];
    let body = order(&app, &owner, "PO-0001", &lines).await;
    assert_eq!(body["lines"].as_array().unwrap().len(), 3);
    assert_eq!(totals(&body), (14.0, 6.0));
    assert_eq!(
        totals(&order(&app, &owner, "PO-0002", &[]).await),
        (0.0, 0.0)
    );
}

#[actix_web::test]
async fn test_purchase_order_totals_equal_adding_up_its_json_lines() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    // Production takes no line under one. The sum of fractions is the point here.
    app.sql("ALTER TABLE po_lines DROP CONSTRAINT ck_po_lines_qty", &[]);
    let lines = [(true, "0.1", 1), (true, "0.2", 3), (true, "2.5", 2)];
    let body = order(&app, &owner, "PO-0001", &lines).await;
    let number = |line: &Value, field: &str| line[field].as_f64().unwrap();
    let (mut cartons, mut units) = (0.0, 0.0);
    let lines = body["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 3);
    for line in lines {
        units += number(line, "qty");
        cartons += number(line, "qty") * number(line, "carton_count");
    }
    // As floats and in this order, with the same error in the last digit.
    assert_eq!(totals(&body), (cartons, units));
}

#[actix_web::test]
async fn test_reorder_row_says_why_its_suggestion_was_rounded() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = insert(&app, "suppliers", json!({"name": "Factory"}));
    type Case = (
        &'static str,
        f64,
        f64,
        Option<i64>,
        Option<i64>,
        Option<&'static str>,
    );
    let cases: [Case; 6] = [
        (
            "A",
            7.0,
            12.0,
            Some(12),
            Some(2),
            Some("Needs 7, rounded to 12 (minimum order 12, packs of 2)"),
        ),
        (
            "B",
            7.0,
            8.0,
            None,
            Some(2),
            Some("Needs 7, rounded to 8 (packs of 2)"),
        ),
        (
            "C",
            7.0,
            10.0,
            Some(10),
            Some(1),
            Some("Needs 7, rounded to 10 (minimum order 10)"),
        ),
        (
            "D",
            2.5,
            3.0,
            None,
            Some(1),
            Some("Needs 2.5, rounded to 3"),
        ),
        ("E", 7.0, 7.0, Some(1), Some(1), None),
        ("F", 7.0, 7.0, None, None, None),
    ];
    for (our_ref, need, _, minimum, pack, _) in cases {
        let sku_id = insert_sku(&app, our_ref).to_string();
        // Half a chair is on hand where half of one is missing.
        let minimum_stock = f64::ceil(need);
        app.sql(
            "UPDATE skus SET reorder_min = $2::int, preferred_supplier_id = $3::uuid WHERE id = $1::uuid",
            &[&sku_id, &minimum_stock.to_string(), &supplier],
        );
        if minimum_stock > need {
            put_on_hand(&app, &sku_id, HERE, "0.5", "1.00");
        }
        insert(
            &app,
            "sku_supplier_prices",
            json!({"sku_id": sku_id, "supplier_id": supplier, "min_order_qty": minimum, "pack_multiple": pack}),
        );
    }
    let rows = owner.get("/api/v1/reorder").await.expect(200);
    for (our_ref, need, suggested, minimum, pack, note) in cases {
        let item = row(&rows, "our_ref", our_ref);
        assert_eq!(item["need_qty"].as_f64(), Some(need), "{our_ref}");
        assert_eq!(item["suggested_qty"].as_f64(), Some(suggested), "{our_ref}");
        assert_eq!(item["min_order_qty"], json!(minimum), "{our_ref}");
        assert_eq!(item["pack_multiple"], json!(pack), "{our_ref}");
        assert_eq!(item.get("suggestion_note"), Some(&json!(note)), "{our_ref}");
    }
}

#[actix_web::test]
async fn test_price_list_says_whether_cin7_generated_it() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let cases = [
        ("Cin7 Retail", true),
        ("Cin7 Tier 10", true),
        (" Cin7 Tier 4 ", true),
        ("Cin7 Tier 0", false),
        ("Decorator", false),
    ];
    for (name, _) in cases {
        insert(&app, "price_lists", json!({"name": name}));
    }
    let options = owner.get("/api/v1/price-lists/options").await.expect(200);
    for (name, generated) in cases {
        let option = row(&options, "name", name);
        assert_eq!(option["is_cin7_generated"], generated, "{name}");
    }
}

/// A selection signed before the flag existed must still match.
#[actix_web::test]
async fn test_the_cin7_flag_leaves_price_list_revisions_alone() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let body = json!({"name": "Cin7 Retail"});
    let list = owner.post("/api/v1/price-lists", body).await.expect(201);
    assert_eq!(list["is_cin7_generated"], true);
    assert_eq!(list["items"], json!([]));
    let page = query(&owner, "price-lists", json!({"q": "Cin7 Retail"})).await;
    // `revision` leaves the flag out.
    let expected = revision("price-lists", &list);
    assert_eq!(page["revisions"], json!({id(&list): expected}));
}
