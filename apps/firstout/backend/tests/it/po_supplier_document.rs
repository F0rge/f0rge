//! Supplier code prefill and the supplier-facing purchase order PDF.

use std::collections::BTreeMap;

use firstout_backend::infrastructure::pdf::{Font, MM, string_width};
use lopdf::{Dictionary, Document, Object, ObjectId, content::Content};
use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        ledger::{id_of, list, post_empty},
        parties::create_party,
        purchase_orders::{
            ORDERS, land_order, landing_form, loose_line, order_line, order_path, raise_order,
            ship_order,
        },
        purchasing::create_supplier,
        reorder::low_sku,
        rows::{business_with_owner, column, insert},
        skus::sku,
        values::{dec, text},
    },
    pdf, row,
};

/// What one supplier calls a SKU.
fn supplier_code(app: &TestApp, item: &Value, supplier_id: &str, code: &str) {
    insert(
        app,
        "sku_supplier_prices",
        json!({"sku_id": item["id"], "supplier_id": supplier_id, "supplier_sku": code}),
    );
}

/// The line as an edit sends it back, with another supplier code.
fn line_payload(line: &Value, code: &Value) -> Value {
    let mut payload = json!({"supplier_code": code});
    for field in [
        "id",
        "sku_id",
        "description",
        "notes",
        "qty",
        "factory_unit_amount",
    ] {
        payload[field] = line[field].clone();
    }
    payload
}

async fn named_sku(client: &Client, our_ref: &str, name: &str, supplier_ref: &str) -> Value {
    sku(our_ref)
        .with("name", name)
        .with("supplier_ref", supplier_ref)
        .create(client)
        .await
}

async fn order_pdf(client: &Client, order: &Value) -> Vec<u8> {
    let printed = client.get(&format!("{}/pdf", order_path(order))).await;
    assert_eq!(printed.status(), 200, "{}", printed.text());
    let kind = printed.header("content-type").unwrap();
    assert!(kind.starts_with("application/pdf"), "{kind}");
    printed.bytes().to_vec()
}

#[track_caller]
fn assert_prints(words: &str, wanted: &[&str], unwanted: &[&str]) {
    for part in wanted {
        assert!(words.contains(part), "{part:?} missing from {words}");
    }
    for part in unwanted {
        assert!(!words.contains(part), "{part:?} printed in {words}");
    }
}

#[actix_web::test]
async fn test_create_fills_supplier_code_and_keeps_a_typed_code() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier_id = create_supplier(&owner, "Diron Codes").await;
    let other_id = create_supplier(&owner, "Other Factory").await;
    let per_supplier = named_sku(&owner, "CODE-PER", "Dining table", "GENERIC-REF").await;
    let fallback = named_sku(&owner, "CODE-FALL", "Side table", "TOP-OAK").await;
    let blank_price = named_sku(&owner, "CODE-BLANK", "Coffee table", "WALNUT-TOP").await;
    let missing = sku("CODE-NONE").with("name", "Stool").create(&owner).await;
    let typed = named_sku(&owner, "CODE-TYPED", "Chair", "SHOULD-NOT-WIN").await;
    supplier_code(&app, &per_supplier, &supplier_id, "DC-23-11G");
    supplier_code(&app, &per_supplier, &other_id, "OTHER-FACTORY");
    supplier_code(&app, &blank_price, &supplier_id, "   ");
    supplier_code(&app, &typed, &supplier_id, "OTHER-CODE");

    let mut typed_line = order_line(&typed, 1, "10.00");
    typed_line["supplier_code"] = json!(" KEEP-ME ");
    let mut loose = loose_line("Loose cushion", 1, "10.00");
    loose["supplier_code"] = json!("LOOSE");
    let lines = json!([
        order_line(&per_supplier, 1, "10.00"),
        order_line(&fallback, 1, "10.00"),
        order_line(&blank_price, 1, "10.00"),
        order_line(&missing, 1, "10.00"),
        typed_line,
        loose,
        loose_line("No code yet", 1, "10.00"),
    ]);
    let created = raise_order(&owner, &supplier_id, lines).await;
    for (name, code) in [
        ("Dining table", Some("DC-23-11G")),
        ("Side table", Some("TOP-OAK")),
        ("Coffee table", Some("WALNUT-TOP")),
        ("Stool", None),
        ("Chair", Some("KEEP-ME")),
        ("Loose cushion", Some("LOOSE")),
        ("No code yet", None),
    ] {
        let line = row(&created["lines"], "name", name);
        assert_eq!(line.get("supplier_code"), Some(&json!(code)), "{name}");
    }
}

#[actix_web::test]
async fn test_update_fills_a_blank_code_and_keeps_a_typed_code() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier_id = create_supplier(&owner, "Update Factory").await;
    let first = named_sku(&owner, "UPD-1", "First table", "REF-1").await;
    let second = named_sku(&owner, "UPD-2", "Second table", "REF-2").await;
    let third = named_sku(&owner, "UPD-3", "Third table", "REF-3").await;
    supplier_code(&app, &first, &supplier_id, "FACTORY-1");
    supplier_code(&app, &second, &supplier_id, "FACTORY-2");

    let body = json!({
        "supplier_id": supplier_id,
        "submit_for_approval": true,
        "lines": [order_line(&first, 2, "15.00")],
    });
    let created = owner.post(ORDERS, body).await.expect(201);
    let path = order_path(&created);
    let mut line = created["lines"][0].clone();
    assert_eq!(line["supplier_code"], "FACTORY-1");

    for (sent, kept) in [
        (json!("HAND"), "HAND"),
        (Value::Null, "FACTORY-1"),
        (json!("   "), "FACTORY-1"),
    ] {
        let change = json!({"lines": [line_payload(&line, &sent)]});
        let edited = owner.patch(&path, change).await.expect(200);
        line = edited["lines"][0].clone();
        assert_eq!(line["supplier_code"], kept, "sent {sent}");
    }

    let mut typed = order_line(&second, 1, "12.00");
    typed["supplier_code"] = json!("KEEP-2");
    let change = json!({
        "lines": [
            line_payload(&line, &line["supplier_code"]),
            typed,
            order_line(&third, 1, "9.00"),
        ],
    });
    let added = owner.patch(&path, change).await.expect(200);
    for (item, code) in [
        (&first, "FACTORY-1"),
        (&second, "KEEP-2"),
        (&third, "REF-3"),
    ] {
        let line = row(&added["lines"], "sku_id", id_of(item));
        assert_eq!(line["supplier_code"], code);
    }
}

#[actix_web::test]
async fn test_reorder_draft_po_fills_supplier_code() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_supplier(&owner, "Reorder Factory").await;
    let with_price = low_sku(&app, &owner, "RO-CODE-A", 1, Some(4), Some(&supplier)).await;
    let fallback = low_sku(&app, &owner, "RO-CODE-B", 1, Some(4), Some(&supplier)).await;
    for (item, code) in [(&with_price, "REF-A"), (&fallback, "REF-B")] {
        let path = format!("/api/v1/skus/{}", id_of(item));
        let change = json!({"supplier_ref": code});
        owner.patch(&path, change).await.expect(200);
    }
    supplier_code(&app, &with_price, &supplier, "FACTORY-9");

    let amount = json!({"supplier_id": supplier, "amount": "50"});
    let body = json!({
        "sku_ids": [with_price["id"], fallback["id"]],
        "factory_unit_amounts": {id_of(&with_price): amount, id_of(&fallback): amount},
    });
    let drafted = owner
        .post("/api/v1/reorder/draft-po", body)
        .await
        .expect(201);
    let orders = list(&drafted["purchase_orders"]);
    assert_eq!(orders.len(), 1);
    for (item, code) in [(&with_price, "FACTORY-9"), (&fallback, "REF-B")] {
        let line = row(&orders[0]["lines"], "sku_id", id_of(item));
        assert_eq!(line["supplier_code"], code);
    }
}

#[actix_web::test]
async fn test_purchase_order_pdf_shows_factory_details_and_hides_our_cost() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = json!({"name": "Diron Factory", "default_currency": "EUR"});
    let supplier = create_party(&owner, "suppliers", supplier).await;
    let supplier_id = text(&supplier["id"]);
    let table = sku("OUR-TBL-1")
        .with("name", "Oak dining table")
        .with("design", "DC-23")
        .with("fabric", "Belgian linen")
        .with("supplier_ref", "GENERIC-REF")
        .create(&owner)
        .await;
    let bare = sku("OUR-TOP-2")
        .with("name", "Bare top")
        .with("design", "Plain")
        .with("fabric", "-")
        .with("supplier_ref", "TOP-ONLY")
        .create(&owner)
        .await;
    let prices = json!({
        "retail_ex_vat": "98765.43",
        "wholesale_ex_vat": "87654.32",
        "stockist_ex_vat": "76543.21",
        "decorator_ex_vat": "65432.10",
    });
    owner
        .patch(&format!("/api/v1/skus/{}", id_of(&table)), prices)
        .await
        .expect(200);
    supplier_code(&app, &table, supplier_id, "DC-23-11G");

    let mut table_line = order_line(&table, 2, "80.00");
    table_line["description"] = json!("Oak dining table 180");
    table_line["notes"] = json!("Confirm oak sample");
    let body = json!({
        "supplier_id": supplier_id,
        "supplier_ref": "PI-2026-14",
        "notes": "Call the factory before cutting.",
        "lines": [table_line, order_line(&bare, 1, "40.00")],
    });
    let order = owner.post(ORDERS, body).await.expect(201);
    ship_order(&owner, &order).await;
    let form = landing_form(
        "17.25",
        ["FAC-EUR", "200.00", "EUR"],
        ["FRE-EUR", "13.00", "ZAR"],
        ["CLR-EUR", "7.00", "ZAR"],
    );
    let landed = land_order(&owner, &order, &form).await.expect(200);
    let costs: Vec<&str> = list(&landed["lines"])
        .iter()
        .map(|line| text(&line["unit_cost_zar"]))
        .collect();
    assert!(costs.iter().all(|cost| !cost.is_empty()));

    let words = pdf::text(&order_pdf(&owner, &order).await);
    let wanted = [
        "Firstout",
        "Diron Factory",
        text(&order["po_number"]),
        "PI-2026-14",
        "Landed",
        "DC-23-11G",
        "TOP-ONLY",
        "Oak dining table 180",
        "OUR-TBL-1",
        "Belgian linen",
        "Confirm oak sample",
        "Call the factory before cutting.",
        "EUR 80.00",
        "EUR 160.00",
        "EUR 40.00",
        "EUR 200.00",
    ];
    assert_prints(
        &words,
        &wanted,
        &["DRAFT", "Finish: -", "98765.43", "17.25"],
    );
    assert_eq!(words.matches("Finish:").count(), 1);
    let private = [
        "unit cost",
        "margin",
        "retail",
        "wholesale",
        "stockist",
        "decorator",
    ];
    assert_prints(&words.to_lowercase(), &[], &private);
    for cost in costs {
        // Python's `f"{cost:.2f}"`, which rounds half to even.
        let cents = format!("{:.2}", dec(cost).round_dp(2));
        assert_prints(&words, &[], &[cost, &cents]);
    }

    let sheet = owner
        .get(&format!("{}/packing-sheet", order_path(&order)))
        .await;
    assert_eq!(sheet.status(), 200, "{}", sheet.text());
    let words = pdf::text(sheet.bytes());
    assert_prints(&words, &["Belgian linen"], &["DC-23-11G"]);
}

#[actix_web::test]
async fn test_pending_purchase_order_pdf_is_marked_draft() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier_id = create_supplier(&owner, "Draft Factory").await;
    let item = sku("DRAFT-REF")
        .with("name", "Draft sofa")
        .with("fabric", "Cotton")
        .with("supplier_ref", "DRAFT-CODE")
        .create(&owner)
        .await;
    let body = json!({
        "supplier_id": supplier_id,
        "submit_for_approval": true,
        "supplier_ref": "PF-1",
        "notes": "Hold the order.",
        "lines": [order_line(&item, 3, "25.00"), loose_line("Extra cushion", 1, "5.00")],
    });
    let order = owner.post(ORDERS, body).await.expect(201);
    assert_eq!(order["status"], "pending_approval");

    let words = pdf::text(&order_pdf(&owner, &order).await);
    let wanted = [
        "DRAFT",
        "not approved",
        "Pending approval",
        "DRAFT-CODE",
        "Cotton",
        "Extra cushion",
        "USD 25.00",
        "USD 75.00",
        "USD 80.00",
        "Hold the order.",
    ];
    assert_prints(&words, &wanted, &[]);

    let path = order_path(&order);
    post_empty(&owner, &format!("{path}/reject"))
        .await
        .expect(200);
    let blocked = owner.get(&format!("{path}/pdf")).await;
    assert_eq!(blocked.status(), 409, "{}", blocked.text());
}

#[actix_web::test]
async fn test_anyone_who_can_view_a_po_can_download_it() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier_id = create_supplier(&owner, "View Factory").await;
    let item = named_sku(&owner, "VIEW-REF", "View chair", "VIEW-CODE").await;
    let lines = json!([order_line(&item, 1, "10.00")]);
    let order = raise_order(&owner, &supplier_id, lines).await;
    let changed = app.sql(
        "UPDATE po_lines SET unit_cost_zar = 543210.99 WHERE id = $1::uuid",
        &[id_of(&order["lines"][0])],
    );
    assert_eq!(changed, 1);

    let warehouse = app.staff("warehouse-po@example.com", "warehouse").await;
    let words = pdf::text(&order_pdf(&warehouse, &order).await);
    assert_prints(&words, &["VIEW-CODE"], &["543210.99"]);
    let person = warehouse.get("/api/v1/auth/me").await.json();
    assert!(!list(&person["permissions"]).contains(&json!("stock.cost.view")));

    let path = format!("{}/pdf", order_path(&order));
    let stranger = app.anonymous().get(&path).await;
    assert_eq!(stranger.status(), 401, "{}", stranger.text());
}

type Matrix = [f32; 6];

/// PDF's `left x right`.
fn times(left: Matrix, right: Matrix) -> Matrix {
    let [a, b, c, d, e, f] = left;
    let [g, h, i, j, k, l] = right;
    [
        a * g + b * i,
        a * h + b * j,
        c * g + d * i,
        c * h + d * j,
        e * g + f * i + k,
        e * h + f * j + l,
    ]
}

/// The base-14 font behind each font name of a page.
fn page_fonts(document: &Document, page: ObjectId) -> BTreeMap<Vec<u8>, Font> {
    let fonts = document.get_page_fonts(page).unwrap();
    let base = |font: &Dictionary| match font.get(b"BaseFont").unwrap().as_name().unwrap() {
        b"Helvetica" => Font::Helvetica,
        b"Helvetica-Bold" => Font::HelveticaBold,
        other => panic!("another font: {}", String::from_utf8_lossy(other)),
    };
    fonts
        .into_iter()
        .map(|(name, font)| (name, base(font)))
        .collect()
}

/// Python's `_pdf_text_outside_page`: the drawn texts that reach into the outer 10 mm of their
/// page, as (page, text, x, y). pypdf hands the tests each text's place; here the page's own
/// instructions are followed.
// harness: proposed, for `support/pdf.rs` when a second test needs it.
fn text_outside_page(pdf: &[u8]) -> Vec<(u32, String, f32, f32)> {
    const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    let document = Document::load_mem(pdf).unwrap();
    let (mut drawn, mut outside) = (0, Vec::new());
    for (number, page) in document.get_pages() {
        let numbers = |operands: &[Object]| -> Vec<f32> {
            operands
                .iter()
                .filter_map(|operand| operand.as_float().ok())
                .collect()
        };
        let media = document
            .get_dictionary(page)
            .unwrap()
            .get(b"MediaBox")
            .unwrap();
        let (_, media) = document.dereference(media).unwrap();
        let media = numbers(media.as_array().unwrap());
        let (width, height) = (media[2] - media[0], media[3] - media[1]);
        let fonts = page_fonts(&document, page);
        let (mut cm, mut saved) = (IDENTITY, Vec::new());
        let (mut line, mut at) = (IDENTITY, IDENTITY);
        let (mut font, mut leading) = ((Font::Helvetica, 0.0), 0.0);
        let content = Content::decode(&document.get_page_content(page)).unwrap();
        for step in content.operations {
            let values = numbers(&step.operands);
            let matrix = || Matrix::try_from(&values[..]).unwrap();
            match step.operator.as_str() {
                "q" => saved.push(cm),
                "Q" => cm = saved.pop().unwrap(),
                "cm" => cm = times(matrix(), cm),
                "BT" => (line, at) = (IDENTITY, IDENTITY),
                "Tm" => (line, at) = (matrix(), matrix()),
                "Tf" => font = (fonts[step.operands[0].as_name().unwrap()], values[0]),
                "TL" => leading = values[0],
                "Td" | "TD" | "T*" => {
                    let [x, y] = match step.operator.as_str() {
                        "T*" => [0.0, -leading],
                        _ => [values[0], values[1]],
                    };
                    if step.operator == "TD" {
                        leading = -y;
                    }
                    line = times([1.0, 0.0, 0.0, 1.0, x, y], line);
                    at = line;
                }
                "Tj" | "TJ" => {
                    let parts = match &step.operands[0] {
                        Object::Array(parts) => parts.clone(),
                        one => vec![one.clone()],
                    };
                    let parts = parts.iter().filter_map(|part| part.as_str().ok());
                    // Windows-1252, and only ASCII in these documents.
                    let words: String = parts.flatten().map(|byte| char::from(*byte)).collect();
                    let advance = string_width(&words, font.0, font.1);
                    let [.., x, y] = times(at, cm);
                    at = times([1.0, 0.0, 0.0, 1.0, advance, 0.0], at);
                    if words.trim().is_empty() {
                        continue;
                    }
                    drawn += 1;
                    let margin = 10.0 * MM;
                    if x < margin
                        || y < margin
                        || y > height - margin
                        || x + advance > width - margin
                    {
                        outside.push((number, words.chars().take(35).collect(), x, y));
                    }
                }
                "'" | "\"" | "Tc" | "Tw" | "Tz" | "Ts" if values != [0.0] => {
                    panic!("teach this reader {}", step.operator)
                }
                _ => {}
            }
        }
    }
    assert!(drawn > 0, "no text at all");
    outside
}

/// A business whose own particulars are these.
async fn seller(app: &TestApp, owner: &Client, name: &str, address: &str, vat_number: &str) {
    owner.get("/api/v1/settings").await.expect(200);
    let changed = app.sql(
        "UPDATE team_settings SET legal_name = $1, address = $2, vat_number = $3",
        &[name, address, vat_number],
    );
    assert_eq!(changed, 1);
}

/// Python calls `build_purchase_order_pdf`. Through the API every field has the same length,
/// but the two whose columns hold 255 characters: the supplier's name and the fabric.
#[actix_web::test]
async fn test_supplier_pdf_paginates_long_notes_and_unbreakable_fields() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    seller(
        &app,
        &owner,
        &format!("Seller {}", "S".repeat(180)),
        &format!("Address {}", "A".repeat(300)),
        &"V".repeat(64),
    )
    .await;
    let supplier_name = format!("Supplier {}", "W".repeat(246));
    let supplier_id = create_supplier(&owner, &supplier_name).await;
    let item = sku(&"F".repeat(64))
        .with("our_barcode", "PAGINATION")
        .with("name", "Long")
        .with("design", "Long")
        .with("fabric", format!("Fabric {}", "B".repeat(248)))
        .create(&owner)
        .await;
    let words = |prefix: &str| -> String {
        let words = (0..700).map(|index| format!("{prefix}_{index:03}"));
        words.collect::<Vec<_>>().join(" ")
    };
    let mut line = order_line(&item, 2, "19.95");
    line["supplier_code"] = json!("C".repeat(128));
    line["description"] = json!("D".repeat(512));
    line["notes"] = json!(words("line_note"));
    let body = json!({
        "supplier_id": supplier_id,
        "submit_for_approval": true,
        "supplier_ref": "R".repeat(128),
        "notes": words("footer_note"),
        "lines": [line],
    });
    let order = owner.post(ORDERS, body).await.expect(201);

    let printed = order_pdf(&owner, &order).await;
    assert!(pdf::pages(&printed).len() > 1);
    let wanted = [
        "line_note_699",
        "footer_note_699",
        "USD 39.90",
        "Grand total",
    ];
    assert_prints(&pdf::text(&printed), &wanted, &[]);
    let outside = text_outside_page(&printed);
    assert!(outside.is_empty(), "{outside:?}");
}

#[actix_web::test]
async fn test_supplier_pdf_treats_dynamic_markup_as_literal_text() {
    const LITERAL: &str = r#"<b>literal instructions</b> & <img src="file:///never-open-me">"#;
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let name = "Seller <b>literal seller</b>";
    seller(&app, &owner, name, "Address & <suite>", "VAT<123>").await;
    let supplier_id = create_supplier(&owner, "Factory <b>literal supplier</b> & Co").await;
    let item = sku("<our-ref>")
        .with("fabric", "<fabric> & finish")
        .create(&owner)
        .await;
    let mut line = order_line(&item, 1, "10.00");
    line["supplier_code"] = json!("<code>ABC</code>");
    line["description"] = json!("A <b>literal description</b>");
    line["notes"] = json!(LITERAL);
    let body = json!({
        "supplier_id": supplier_id,
        "submit_for_approval": true,
        "supplier_ref": "<ref>ABC</ref>",
        "notes": LITERAL,
        "lines": [line],
    });
    let order = owner.post(ORDERS, body).await.expect(201);

    let printed = order_pdf(&owner, &order).await;
    let words = pdf::text(&printed);
    let words: Vec<&str> = words.split_whitespace().collect();
    let wanted = [
        "<b>literal supplier</b>",
        "<ref>ABC</ref>",
        "<b>literal seller</b>",
        "Address & <suite>",
        "VAT<123>",
        "<code>ABC</code>",
        "<b>literal description</b>",
        "<our-ref>",
        "<fabric> & finish",
        "<b>literal instructions</b>",
        "file:///never-open-me",
    ];
    assert_prints(&words.join(" "), &wanted, &[]);
    let document = Document::load_mem(&printed).unwrap();
    for page in document.get_pages().into_values() {
        let annotations = document.get_page_annotations(page).unwrap();
        assert!(annotations.is_empty(), "{annotations:?}");
    }
    let outside = text_outside_page(&printed);
    assert!(outside.is_empty(), "{outside:?}");
}

#[actix_web::test]
async fn test_historical_blank_supplier_code_is_resolved_without_rewriting_line() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier_id = create_supplier(&owner, "Historical Factory").await;
    let item = named_sku(&owner, "HIST-REF", "Historical chair", "GENERIC-HIST").await;
    supplier_code(&app, &item, &supplier_id, "FACTORY-HIST");
    let lines = json!([order_line(&item, 1, "12.00")]);
    let order = raise_order(&owner, &supplier_id, lines).await;
    let line_id = id_of(&order["lines"][0]);
    let changed = app.sql(
        "UPDATE po_lines SET supplier_code = NULL WHERE id = $1::uuid",
        &[line_id],
    );
    assert_eq!(changed, 1);
    let line = || {
        app.rows(
            "SELECT supplier_code, updated_at, factory_unit_amount::text, qty::text
             FROM po_lines WHERE id = $1::uuid",
            &[line_id],
        )
    };
    let before = line();
    let printed = order_pdf(&owner, &order).await;
    assert_prints(&pdf::text(&printed), &["FACTORY-HIST"], &[]);
    assert_eq!(line(), before);
}

/// An order for two of a chair whose line has no supplier code, as an older release left it.
/// Both businesses have the same numbers and names; only the factory's code differs.
/// Returns the IDs of the order, its line, the SKU and the supplier.
fn old_order(app: &TestApp, team_id: &str, code: &str) -> [String; 4] {
    let supplier = insert(
        app,
        "suppliers",
        json!({"team_id": team_id, "name": "Same factory", "default_currency": "USD"}),
    );
    let chair = insert(
        app,
        "skus",
        json!({"team_id": team_id, "our_ref": "SAME-PO900", "our_barcode": "SAME-PO900",
               "name": "Supplier chair", "design": "Same design", "fabric": "Same fabric",
               "supplier_ref": "GENERIC-CODE"}),
    );
    let order = insert(
        app,
        "purchase_orders",
        json!({"team_id": team_id, "po_number": "PO-900-SAME", "supplier_id": supplier,
               "status": "open"}),
    );
    let line = insert(
        app,
        "po_lines",
        json!({"team_id": team_id, "po_id": order, "sku_id": chair, "qty": 2,
               "factory_unit_amount": "15.00", "unit_cost_zar": "765432.10"}),
    );
    insert(
        app,
        "sku_supplier_prices",
        json!({"team_id": team_id, "sku_id": chair, "supplier_id": supplier, "supplier_sku": code}),
    );
    [order, line, chair, supplier]
}

#[actix_web::test]
async fn test_supplier_pdf_and_lookup_respect_migrated_tenant_isolation() {
    let app = TestApp::new().await;
    let (own, caller) = business_with_owner(&app, "proof-own");
    let (foreign, _) = business_with_owner(&app, "proof-foreign");
    for table in ["users", "memberships"] {
        let demote = format!("UPDATE {table} SET role = 'warehouse' WHERE team_id = $1::uuid");
        assert_eq!(app.sql(&demote, &[&own]), 1);
    }
    let [order, line, ..] = old_order(&app, &own, "OWN-FACTORY-CODE");
    let [foreign_order, _, foreign_sku, foreign_supplier] =
        old_order(&app, &foreign, "FOREIGN-FACTORY-CODE");

    let printed = order_pdf(&caller, &json!({"id": order})).await;
    assert_prints(
        &pdf::text(&printed),
        &["OWN-FACTORY-CODE", "USD 30.00"],
        &["FOREIGN-FACTORY-CODE", "765432.10"],
    );
    // Not the router's own 404.
    for path in [
        format!("{ORDERS}/{foreign_order}/pdf"),
        format!("/api/v1/skus/{foreign_sku}/supplier-prices"),
        format!("/api/v1/suppliers/{foreign_supplier}/contacts"),
    ] {
        let hidden = caller.get(&path).await;
        assert_eq!(hidden.status(), 404, "{path}: {}", hidden.text());
        assert_ne!(hidden.detail(), "Not Found", "{path}");
    }
    // Python asks `supplier_code_for_sku` for both businesses' codes. The list of supplier
    // prices reads the same table.
    let prices = caller.get("/api/v1/supplier-prices").await.expect(200);
    let codes: Vec<&str> = list(&prices["items"])
        .iter()
        .map(|price| text(&price["supplier_sku"]))
        .collect();
    assert_eq!(codes, ["OWN-FACTORY-CODE"]);
    assert_eq!(
        column(&app, "po_lines", "supplier_code", &line),
        Value::Null
    );
}
