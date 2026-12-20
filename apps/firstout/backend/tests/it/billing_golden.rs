//! What Python's own tests leave open about invoices, credit notes, payments and bills:
//! refusals, 422 bodies, number formats, which edit writes a row, printed text, and the
//! journals and history each step leaves. Every answer is compared with the Python app's, as
//! in `ledger_golden.rs`. The clock stands still and moves one minute per request, so the
//! times in the rows say which request wrote them.

use actix_web::http::Method;
use chrono::{NaiveDateTime, TimeDelta};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    ledger_golden::Transcript,
    support::{
        Client, Response, TestApp,
        factories::{
            bills::imported_bill, books::lock_period, invoices::imported_invoice, rows::insert,
            stock::put_on_hand,
        },
        pdf,
    },
};

const INVOICES: &str = "invoices";
const PAYMENTS: &str = "payments";
const BILLS: &str = "bills";
const CREDIT_NOTES: &str = "credit-notes";
const PDF: &[u8] = b"%PDF-1.4 synthetic";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\nsynthetic";

struct Walk<'a> {
    app: &'a TestApp,
    log: Transcript,
    steps: usize,
}

impl<'a> Walk<'a> {
    fn new(app: &'a TestApp) -> Self {
        app.fakes().clock.freeze("2026-10-15T08:00:00.123456Z");
        Self {
            app,
            log: Transcript::default(),
            steps: 0,
        }
    }

    fn step(&mut self, what: &str) -> String {
        self.steps += 1;
        format!("{} {what}", self.steps)
    }

    fn answered(&mut self, what: &str, answer: &Response) -> Value {
        let text = answer.text();
        let body: Value = serde_json::from_str(&text).unwrap_or_else(|_| text.into());
        let mut shown = body.clone();
        tidy(&mut shown);
        self.note(what, json!({"status": answer.status(), "body": shown}));
        body
    }

    async fn get(&mut self, client: &Client, path: &str, what: &str) -> Value {
        let answer = client.get(&format!("/api/v1/{path}")).await;
        self.answered(what, &answer)
    }

    async fn post(&mut self, client: &Client, path: &str, body: Value, what: &str) -> Value {
        let answer = client.post(&format!("/api/v1/{path}"), body).await;
        self.answered(what, &answer)
    }

    async fn patch(&mut self, client: &Client, path: &str, body: Value, what: &str) -> Value {
        let answer = client.patch(&format!("/api/v1/{path}"), body).await;
        self.answered(what, &answer)
    }

    async fn delete(&mut self, client: &Client, path: &str, what: &str) {
        let answer = client.delete(&format!("/api/v1/{path}")).await;
        self.answered(what, &answer);
    }

    async fn attach(&mut self, client: &Client, bill: &str, file: (&str, &[u8])) -> Value {
        let request = client.request(Method::POST, &format!("/api/v1/bills/{bill}/attachments"));
        let part = [("file", file.0, "text/plain", file.1)];
        let answer = request.multipart(&[], &part).send().await;
        self.answered(&format!("attach {:.20}", file.0), &answer)
    }

    /// The words on the page, or the refusal.
    async fn print(&mut self, client: &Client, path: &str, what: &str) {
        let answer = client.get(&format!("/api/v1/{path}/pdf")).await;
        if answer.status() != 200 {
            self.answered(what, &answer);
            return;
        }
        let kind = answer.header("content-type").unwrap_or_default().to_owned();
        let text = pdf::text(answer.bytes())
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let text = if what == "print applied" {
            sort_receipt_allocations(&text)
        } else {
            text
        };
        self.note(what, json!({"type": kind, "text": text}));
    }

    fn note(&mut self, what: &str, value: Value) {
        let step = self.step(what);
        self.log.note(&step, value);
        self.app.fakes().clock.advance(TimeDelta::minutes(1));
    }

    /// The journals, the history and the documents as the tables hold them.
    fn books(&mut self, tables: &[&str]) {
        let journals = "SELECT concat_ws('|', e.document_type, e.memo, e.entry_date, e.status, e.source, e.journal_number) AS journal,
                    string_agg(concat_ws(' ', a.code, l.debit_zar, l.credit_zar), ', ' ORDER BY a.code, l.debit_zar, l.credit_zar) AS lines
             FROM journal_entries e JOIN journal_lines l ON l.entry_id = e.id JOIN accounts a ON a.id = l.account_id
             GROUP BY e.id ORDER BY 1, 2";
        let events =
            "SELECT concat_ws('|', document_type, action, note, u.email) AS event, count(*)
             FROM books_events LEFT JOIN users u ON u.id = actor_user_id GROUP BY 1 ORDER BY 1";
        for query in [journals, events].iter().chain(tables) {
            let mut rows = Value::Array(self.app.rows(query, &[]));
            tidy(&mut rows);
            let what: String = query.split_whitespace().skip(1).take(4).collect();
            self.note(&what, rows);
        }
    }
}

/// Python does not order allocation rows. Keep each document number with its amount and
/// currency, and preserve the rest of the receipt's reading order.
fn sort_receipt_allocations(text: &str) -> String {
    let tail = [" Amount received ", " Amount paid "]
        .into_iter()
        .find_map(|label| text.split_once(label).map(|(_, tail)| tail))
        .expect("receipt has a total");
    let allocations = tail.splitn(3, ' ').nth(2).unwrap_or_default();
    let (rows, on_account) = allocations.split_at(
        allocations
            .find("Stays on account")
            .unwrap_or(allocations.len()),
    );
    let fields = rows.split_whitespace().collect::<Vec<_>>();
    let rows = fields.chunks_exact(3);
    assert!(
        rows.remainder().is_empty(),
        "receipt has a partial allocation row: {text}"
    );
    let mut sorted = rows.collect::<Vec<_>>();
    sorted.sort_unstable();
    let before_rows = text[..text.len() - allocations.len()].trim_end();
    std::iter::once(before_rows)
        .chain(sorted.into_iter().flatten().copied())
        .chain((!on_account.is_empty()).then_some(on_account))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Allocations come in the order of their random IDs: by amount instead. And the exact times
/// count here, so `Transcript` must not blank them.
fn tidy(value: &mut Value) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(tidy),
        Value::Object(fields) => {
            if let Some(Value::Array(rows)) = fields.get_mut("allocations") {
                rows.sort_by_key(|row| row["amount"].to_string());
            }
            // A hash over IDs that differ from run to run.
            if let Some(revision) = fields.get_mut("price_revision") {
                *revision = json!(revision.as_str().map(str::len));
            }
            fields.values_mut().for_each(tidy);
        }
        Value::String(text) if text.parse::<NaiveDateTime>().is_ok() => {
            // Rows the test wrote itself have the real time.
            let is_frozen = ["2026-10-15", "2026-11-02"]
                .iter()
                .any(|day| text.starts_with(day));
            *text = if is_frozen {
                format!("at {text}")
            } else {
                "by the test".into()
            };
        }
        _ => {}
    }
}

const INVOICE_ROWS: &str = "SELECT invoice_number AS number, to_jsonb(i) - '{id,team_id,customer_id,invoice_number,cin7_source_payload}'::text[] AS invoice
     FROM tax_invoices i WHERE NOT is_archive ORDER BY invoice_number COLLATE \"C\"";
const LINE_ROWS: &str =
    "SELECT n.invoice_number AS number, to_jsonb(l) - '{id,team_id,invoice_id}'::text[] AS line
     FROM invoice_lines l JOIN tax_invoices n ON n.id = l.invoice_id
     WHERE NOT is_archive ORDER BY n.invoice_number COLLATE \"C\", l.sort_order";
const PAYMENT_ROWS: &str = "SELECT payment_number AS number, to_jsonb(p) - '{id,team_id,payment_number}'::text[] AS payment
     FROM payments p ORDER BY payment_number COLLATE \"C\"";
const ALLOCATION_ROWS: &str = "SELECT p.payment_number AS number, to_jsonb(a) - '{id,team_id,payment_id}'::text[] AS allocation
     FROM payment_allocations a JOIN payments p ON p.id = a.payment_id
     ORDER BY p.payment_number COLLATE \"C\", a.amount, a.cleared_zar";
const BILL_ROWS: &str = "SELECT bill_number AS number, to_jsonb(b) - '{id,team_id,cin7_source_payload,pdf_storage_key,created_at}'::text[] AS bill
     FROM bills b WHERE NOT is_archive ORDER BY bill_number COLLATE \"C\"";
const BILL_LINE_ROWS: &str = "SELECT n.bill_number AS number, to_jsonb(l) - '{id,team_id,bill_id}'::text[] AS line
     FROM bill_lines l JOIN bills n ON n.id = l.bill_id ORDER BY n.bill_number COLLATE \"C\", l.sort_order";
const CREDIT_NOTE_ROWS: &str = "SELECT credit_note_number AS number, to_jsonb(c) - '{id,team_id,invoice_id}'::text[] AS credit_note
     FROM credit_notes c ORDER BY credit_note_number COLLATE \"C\"";

fn id(record: &Value) -> String {
    let id = record["id"].as_str();
    id.unwrap_or_else(|| panic!("no record: {record}"))
        .to_owned()
}

fn sku(app: &TestApp, our_ref: &str, extra: Value) -> String {
    let mut row = json!({
        "our_ref": our_ref, "our_barcode": format!("B-{our_ref}"), "name": format!("Item {our_ref}"),
        "design": our_ref, "fabric": "Oak", "retail_ex_vat": "100.00",
    });
    let extra = extra.as_object().unwrap().clone();
    row.as_object_mut().unwrap().extend(extra);
    insert(app, "skus", row)
}

fn customer(app: &TestApp, name: &str, extra: Value) -> String {
    let mut row = json!({"name": name, "customer_type": "retail", "price_classification": "Retail", "price_tier": "standard"});
    let extra = extra.as_object().unwrap().clone();
    row.as_object_mut().unwrap().extend(extra);
    insert(app, "customers", row)
}

fn supplier(app: &TestApp, name: &str, currency: &str) -> String {
    let row = json!({"name": name, "default_currency": currency});
    insert(app, "suppliers", row)
}

fn line(description: &str, qty: i64, unit: &str) -> Value {
    json!({"description": description, "qty": qty, "unit_ex_vat": unit})
}

#[actix_web::test]
async fn invoices_answer_as_python_did() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let till = app.sign_in("till@example.com").await;
    let books = app.sign_in("books@example.com").await;
    let mut walk = Walk::new(&app);

    let seat = sku(
        &app,
        "SEAT",
        json!({"category": "SEATING", "carton_count": 2, "retail_ex_vat": "999.99", "wholesale_ex_vat": "500.005"}),
    );
    let table = sku(
        &app,
        "TABLE",
        json!({"category": "TABLES", "retail_ex_vat": "86.9565"}),
    );
    let delivery = sku(&app, "DELIVERY", json!({"exclude_from_commission": true}));
    let pair = sku(&app, "PAIR", json!({"sell_multiple": 2, "min_sell_qty": 4}));
    let gone = sku(&app, "GONE", json!({"is_archived": true}));
    let hidden = sku(&app, "HIDDEN", json!({"is_sellable": false}));
    let unpriced = sku(&app, "FREE", json!({"retail_ex_vat": null}));
    put_on_hand(&app, &seat, "Kramerville", "3", "1200");
    let list = insert(&app, "price_lists", json!({"name": "Friends"}));
    insert(
        &app,
        "price_list_items",
        json!({"price_list_id": list, "sku_id": table, "unit_ex_vat": "70.00"}),
    );
    let ann = customer(
        &app,
        "Ann",
        json!({"email": "ann@example.com", "billing_address": "1 Road\nTown", "vat_number": "4000000000"}),
    );
    let trade = customer(
        &app,
        "Trade %",
        json!({"customer_type": "trade", "price_classification": "Wholesale", "payment_terms_days": 7, "price_list_id": list}),
    );
    let held = customer(&app, "Held", json!({"on_hold": true, "credit_limit": "50"}));
    let limited = customer(
        &app,
        "Limited",
        json!({"credit_limit": "200", "payment_terms_days": 0}),
    );
    let away = customer(&app, "Away", json!({"is_archived": true}));
    let nobody = Uuid::nil().to_string();

    let body = |customer: &str, lines: Value| json!({"customer_id": customer, "issue_date": "2026-10-01", "lines": lines});
    let with = |mut body: Value, extra: Value| {
        let extra = extra.as_object().unwrap().clone();
        body.as_object_mut().unwrap().extend(extra);
        body
    };
    let one = || json!([line("Desk", 1, "100")]);

    let mut made = Vec::new();
    for (index, body) in [
        body(&ann, json!([line("Desk", 3, "33.33"), line("Lamp", 1, "0.05")])),
        body(&ann, json!([{"description": "Seat", "qty": 2, "sku_id": seat, "discount_percent": 12.5},
            {"description": "Tables", "qty": 3, "sku_id": table, "discount_percent": "7.005"},
            {"description": "Delivery", "qty": 1, "sku_id": delivery}, {"description": "Fitting", "qty": "2", "unit_ex_vat": 10.005, "discount_percent": "50.0"}])),
        with(body(&trade, json!([{"description": "Seat", "qty": 1, "sku_id": seat}, {"description": "Table", "qty": 1, "sku_id": table}])),
            json!({"note_printed": "  Thank you \n", "note_internal": "   ", "due_date": "2026-10-10"})),
        with(body(&ann, one()), json!({"payment": {"tender": "eft", "reference": " ref ", "paid_on": "2026-10-02"}})),
        with(body(&held, one()), json!({"credit_override": true, "credit_override_reason": " trusted "})),
        body(&limited, one()),
        with(body(&ann, json!([line("Fraction", 7, "1.234567")])), json!({"issue_date": "2026-08-01"})),
        body(&ann, json!([{"description": "Pairs", "qty": 5, "sku_id": pair}])),
        body(&ann, json!([line("Nothing", 1, "0.001"), line("Desk", 1, "10")])),
    ]
    .into_iter()
    .enumerate()
    {
        made.push(walk.post(&owner, INVOICES, body, &format!("create {index}")).await);
    }
    walk.post(
        &books,
        INVOICES,
        body(
            &ann,
            json!([{"description": "Seat", "qty": 1, "sku_id": seat, "discount_percent": 5}]),
        ),
        "books has no discount permission",
    )
    .await;
    walk.post(
        &till,
        INVOICES,
        json!({}),
        "till may not, before validation",
    )
    .await;

    let refusals = [
        json!({}),
        json!([]),
        body("x", json!([])),
        body(
            &ann,
            json!([{}, {"description": "", "qty": 0, "unit_ex_vat": 0, "discount_percent": 101}, {"description": "x", "qty": 1.5}]),
        ),
        body(
            &ann,
            json!([{"description": "x", "qty": 1}, {"description": "x", "qty": 1, "sku_id": seat, "unit_ex_vat": 5}]),
        ),
        body(
            &ann,
            json!([{"description": "x", "qty": 1, "sku_id": seat, "unit_ex_vat": 5}]),
        ),
        with(
            body(&ann, one()),
            json!({"due_date": "2026-09-30", "note_printed": "x".repeat(2001)}),
        ),
        with(body(&ann, one()), json!({"due_date": "2026-09-30"})),
        with(
            body(&ann, one()),
            json!({"payment": {"tender": "eft", "paid_on": "2026-09-30"}}),
        ),
        with(
            body(&ann, one()),
            json!({"payment": {"tender": "deposit", "paid_on": "x", "reference": "r".repeat(201)}}),
        ),
        body(&nobody, one()),
        body(&away, one()),
        body(&held, one()),
        body(&limited, one()),
        with(
            body(&held, one()),
            json!({"credit_override": true, "credit_override_reason": " "}),
        ),
        body(&ann, json!([line("Nothing", 1, "0.001")])),
        body(
            &ann,
            json!([{"description": "x", "qty": 1, "sku_id": nobody}]),
        ),
        body(
            &ann,
            json!([{"description": "x", "qty": 1, "sku_id": gone}]),
        ),
        body(
            &ann,
            json!([{"description": "x", "qty": 1, "sku_id": hidden}]),
        ),
        body(
            &ann,
            json!([{"description": "x", "qty": 1, "sku_id": unpriced}]),
        ),
        with(body(&ann, one()), json!({"sales_staff_id": nobody})),
    ];
    for (index, body) in refusals.iter().enumerate() {
        walk.post(&owner, INVOICES, body.clone(), &format!("refuse {index}"))
            .await;
    }
    for (index, mut body) in refusals.into_iter().enumerate() {
        if let Some(body) = body.as_object_mut() {
            body.remove("issue_date");
        }
        walk.post(
            &owner,
            "invoices/preview",
            body,
            &format!("preview {index}"),
        )
        .await;
    }
    let priced = json!({"customer_id": trade, "lines": [{"description": "Seat", "qty": 2, "sku_id": seat, "discount_percent": "10"},
        {"description": "Table", "qty": 1, "sku_id": table}, line("Work", 3, "19.999"), {"description": "Pairs", "qty": 3, "sku_id": pair}]});
    walk.post(&owner, "invoices/preview", priced.clone(), "preview")
        .await;
    walk.post(&books, "invoices/preview", priced.clone(), "books previews")
        .await;
    walk.post(&till, "invoices/preview", priced, "till previews")
        .await;

    let colleague = insert(
        &app,
        "sales_staff",
        json!({"name": "Sam Smith", "commission_rate": "5", "is_active": true}),
    );
    let retired = insert(
        &app,
        "sales_staff",
        json!({"name": "Old Hand", "short_name": "Oldie", "commission_rate": "5", "is_active": false}),
    );
    walk.post(&owner, INVOICES, body(&ann, one()), "names no colleague")
        .await;
    walk.post(
        &owner,
        INVOICES,
        with(body(&ann, one()), json!({"sales_staff_id": retired})),
        "names a retired one",
    )
    .await;
    let sold = walk
        .post(
            &owner,
            INVOICES,
            with(
                body(&ann, one()),
                json!({"sales_staff_id": colleague, "issue_date": "2026-11-01"}),
            ),
            "names a colleague",
        )
        .await;
    made.push(sold);

    let first = format!("{INVOICES}/{}", id(&made[0]));
    for (index, body) in [
        json!({}),
        json!({"note_internal": " call first "}),
        json!({"note_internal": "call first"}),
        json!({"note_internal": null, "sales_staff_id": null}),
        json!({"note_internal": "  ", "sales_staff_id": colleague}),
        json!({"sales_staff_id": colleague}),
        json!({"sales_staff_id": retired}),
        json!({"sales_staff_id": null}),
        json!({"sales_staff_id": nobody, "note_internal": "lost"}),
        json!({"note_printed": "no", "note_internal": "x".repeat(2001)}),
        json!([]),
    ]
    .into_iter()
    .enumerate()
    {
        walk.patch(&owner, &first, body, &format!("change {index}"))
            .await;
    }
    walk.patch(&till, &first, json!({}), "till may not change")
        .await;
    for action in ["restore", "archive", "archive", "restore"] {
        walk.post(&owner, &format!("{first}/{action}"), Value::Null, action)
            .await;
    }
    walk.post(
        &books,
        &format!("{first}/archive"),
        Value::Null,
        "books archives",
    )
    .await;
    walk.post(
        &till,
        &format!("{first}/archive"),
        Value::Null,
        "till archives",
    )
    .await;

    let imported = imported_invoice(
        &app,
        "CIN-1",
        &ann,
        "Old sofa",
        ["100.00", "15.0049", "115.0049"],
    );
    let historic = format!("{INVOICES}/{imported}");
    walk.get(&owner, &historic, "imported").await;
    walk.print(&owner, &historic, "print imported").await;
    walk.patch(&owner, &historic, json!({}), "change imported")
        .await;
    walk.post(
        &owner,
        &format!("{historic}/archive"),
        Value::Null,
        "archive imported",
    )
    .await;
    for record in &made {
        if record["id"].is_string() {
            let path = format!("{INVOICES}/{}", id(record));
            walk.get(&till, &path, "till reads").await;
            walk.print(&till, &path, "print").await;
        }
    }
    for path in [&nobody, "x"] {
        walk.get(&owner, &format!("{INVOICES}/{path}"), "unknown")
            .await;
        walk.print(&owner, &format!("{INVOICES}/{path}"), "print unknown")
            .await;
    }
    for query in [
        "",
        "?limit=2&offset=1",
        "?q=ann",
        "?q=%25",
        "?q=INV-000_",
        "?q=CIN",
        "?q=nothing",
        "?limit=0",
        "?offset=100",
    ] {
        walk.get(
            &till,
            &format!("{INVOICES}{query}"),
            &format!("list {query}"),
        )
        .await;
    }
    walk.get(&till, "invoices/summary", "summary").await;
    walk.get(&app.anonymous(), INVOICES, "no session").await;
    lock_period(&owner, "2026-07-01", "2026-07-31").await;
    let late = with(
        body(&ann, one()),
        json!({"issue_date": "2026-07-31", "sales_staff_id": colleague}),
    );
    walk.post(&owner, INVOICES, late.clone(), "locked period")
        .await;
    let paid_early = with(
        late,
        json!({"payment": {"tender": "cash", "paid_on": "2026-08-01"}}),
    );
    walk.post(&owner, INVOICES, paid_early, "locked period, paid")
        .await;
    walk.books(&[INVOICE_ROWS, LINE_ROWS, PAYMENT_ROWS]);
    walk.log.compare("billing_invoices");
}

#[actix_web::test]
async fn credit_notes_answer_as_python_did() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let till = app.sign_in("till@example.com").await;
    let mut walk = Walk::new(&app);
    let seat = sku(
        &app,
        "SEAT",
        json!({"category": "SEATING", "retail_ex_vat": "333.335"}),
    );
    let ann = customer(
        &app,
        "Ann",
        json!({"email": "ann@example.com", "billing_address": "1 Road"}),
    );
    let trade = customer(
        &app,
        "Trade",
        json!({"customer_type": "trade", "price_classification": "Wholesale"}),
    );
    let invoice = |customer: &str, lines: Value| json!({"customer_id": customer, "issue_date": "2026-10-01", "lines": lines});
    let mut made = Vec::new();
    for body in [
        invoice(
            &ann,
            json!([{"description": "Seat", "qty": 3, "sku_id": seat, "discount_percent": 10}, line("Work", 1, "0.33")]),
        ),
        invoice(
            &trade,
            json!([{"description": "Seat", "qty": 1, "sku_id": seat}]),
        ),
        invoice(&ann, json!([line("Desk", 1, "100")])),
    ] {
        made.push(id(&walk.post(&owner, INVOICES, body, "invoice").await));
    }
    let pay = |invoice: &str, amount: &str| json!({"direction": "in", "invoice_id": invoice, "amount": amount, "currency": "ZAR", "paid_on": "2026-10-03"});
    walk.post(&owner, PAYMENTS, pay(&made[2], "40"), "part paid")
        .await;
    app.sql("UPDATE team_settings SET vat_rate = 0.2", &[]);
    let imported = imported_invoice(
        &app,
        "CIN-1",
        &ann,
        "Old sofa",
        ["100.00", "15.0000", "115.0000"],
    );
    let nobody = Uuid::nil().to_string();
    let mut notes = Vec::new();
    for body in [
        json!({"invoice_id": made[0], "reason": " Damaged "}),
        json!({"invoice_id": made[1]}),
        json!({"invoice_id": made[2], "reason": ""}),
        json!({"invoice_id": made[0], "reason": "again"}),
        json!({"invoice_id": imported}),
        json!({"invoice_id": nobody}),
        json!({"invoice_id": "x", "reason": 5}),
        json!({}),
    ] {
        notes.push(walk.post(&owner, CREDIT_NOTES, body, "credit").await);
    }
    walk.post(&till, CREDIT_NOTES, json!({}), "till may not")
        .await;
    walk.post(&owner, PAYMENTS, pay(&made[0], "1"), "pay a credited one")
        .await;
    for note in &notes[..3] {
        let path = format!("{CREDIT_NOTES}/{}", id(note));
        walk.get(&till, &path, "read").await;
        walk.print(&till, &path, "print").await;
    }
    for invoice in &made {
        let path = format!("{INVOICES}/{invoice}");
        walk.get(&owner, &path, "credited invoice").await;
        walk.print(&owner, &path, "print credited invoice").await;
    }
    let template = json!({"paid_stamp": false});
    let template = owner
        .put("/api/v1/settings/document-template", template)
        .await;
    walk.answered("no stamp", &template);
    let credited = format!("{INVOICES}/{}", made[2]);
    walk.print(&owner, &credited, "credited without a stamp")
        .await;
    for path in [&nobody, "x"] {
        walk.get(&owner, &format!("{CREDIT_NOTES}/{path}"), "unknown")
            .await;
        walk.print(&owner, &format!("{CREDIT_NOTES}/{path}"), "print unknown")
            .await;
    }
    let many = vec![format!("invoice_id={nobody}"); 101].join("&");
    for query in [
        String::new(),
        "?limit=1&offset=1".into(),
        "?q=trade".into(),
        "?q=CN-0001".into(),
        "?q=INV-0003".into(),
        format!("?invoice_id={}&invoice_id={}", made[0], made[2]),
        format!("?invoice_id={nobody}"),
        "?invoice_id=x&limit=x".into(),
        format!("?{many}"),
    ] {
        let path = format!("{CREDIT_NOTES}{query}");
        walk.get(&till, &path, &format!("list {}", query.len()))
            .await;
    }
    for query in ["", "?q=ann"] {
        walk.get(&owner, &format!("{INVOICES}{query}"), "invoices")
            .await;
    }
    walk.get(&owner, "invoices/summary", "summary").await;
    app.fakes().clock.freeze("2026-11-02T08:00:00Z");
    let next = walk
        .post(
            &owner,
            INVOICES,
            invoice(&ann, json!([line("Desk", 1, "100")])),
            "at the new rate",
        )
        .await;
    lock_period(&owner, "2026-11-01", "2026-11-30").await;
    walk.post(
        &owner,
        CREDIT_NOTES,
        json!({"invoice_id": next["id"]}),
        "credit in a locked period",
    )
    .await;
    walk.get(&owner, &format!("{INVOICES}/{}", id(&next)), "not credited")
        .await;
    walk.books(&[INVOICE_ROWS, CREDIT_NOTE_ROWS]);
    walk.log.compare("billing_credit_notes");
}

#[actix_web::test]
async fn payments_answer_as_python_did() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let till = app.sign_in("till@example.com").await;
    let books = app.sign_in("books@example.com").await;
    let mut walk = Walk::new(&app);
    let ann = customer(&app, "Ann", json!({"billing_address": "1 Road"}));
    let bob = customer(&app, "Bob", json!({}));
    let away = customer(&app, "Away", json!({"is_archived": true}));
    let wood = supplier(&app, "Wood", "ZAR");
    let steel = supplier(&app, "Steel", "USD");
    let nobody = Uuid::nil().to_string();
    let mut invoices = Vec::new();
    for (customer, day, amount) in [
        (&ann, "2026-10-01", "100"),
        (&ann, "2026-10-02", "200.55"),
        (&bob, "2026-10-03", "50"),
        (&ann, "2026-10-20", "10"),
    ] {
        let body =
            json!({"customer_id": customer, "issue_date": day, "lines": [line("Desk", 1, amount)]});
        invoices.push(id(&walk.post(&owner, INVOICES, body, "invoice").await));
    }
    let mut bills = Vec::new();
    for (supplier, currency, fx, amount, status) in [
        (&wood, "ZAR", Value::Null, "100", "approved"),
        (&steel, "usd", json!("18.123456"), "100.01", "approved"),
        (&steel, "USD", json!(17), "33.33", "approved"),
        (&wood, "ZAR", Value::Null, "5", "draft"),
        (&steel, "USD", json!("0.02"), "10", "approved"),
        (&wood, "ZAR", Value::Null, "7", "approved"),
    ] {
        let body = json!({"supplier_id": supplier, "supplier_ref": format!("REF-{}", bills.len()), "issue_date": "2026-10-01",
            "currency": currency, "fx_to_zar": fx, "approval_status": status,
            "lines": [{"description": "Wood", "qty": 1, "unit_amount": amount}]});
        bills.push(id(&walk.post(&owner, BILLS, body, "bill").await));
    }
    walk.post(
        &owner,
        &format!("{BILLS}/{}/void", bills[5]),
        Value::Null,
        "void a bill",
    )
    .await;
    let imported = imported_invoice(&app, "CIN-1", &ann, "Old", ["100.00", "15.00", "115.00"]);
    let imported_bill = imported_bill(&app, "CB-1", &wood, "SUP-9", 1);
    let accounts = app.rows("SELECT id, code FROM accounts", &[]);
    let account = |code: &str| {
        let found = accounts.iter().find(|row| row["code"] == code).unwrap();
        found["id"].clone()
    };
    let cash = account("1120");
    let rent = account("5000");

    let base = |direction: &str, amount: Value| json!({"direction": direction, "amount": amount, "currency": "ZAR", "paid_on": "2026-10-05"});
    let with = |mut body: Value, extra: Value| {
        let extra = extra.as_object().unwrap().clone();
        body.as_object_mut().unwrap().extend(extra);
        body
    };
    let mut made = Vec::new();
    for (index, body) in [
        with(base("in", json!("40")), json!({"invoice_id": invoices[0], "tender": "eft", "reference": "  ref 1 "})),
        with(base("in", json!(75)), json!({"invoice_id": invoices[0], "reference": "  "})),
        with(base("in", json!("1")), json!({"invoice_id": invoices[0]})),
        with(base("in", json!("230.64")), json!({"invoice_id": invoices[1]})),
        with(base("in", json!("1.005")), json!({"invoice_id": invoices[1]})),
        with(base("in", json!("0")), json!({"invoice_id": invoices[1]})),
        with(base("in", json!("-5")), json!({"invoice_id": invoices[1]})),
        with(base("in", json!("10.5000")), json!({"invoice_id": invoices[1], "bank_account_id": cash, "tender": "cash", "currency": "zar"})),
        with(base("in", json!("10")), json!({"invoice_id": invoices[1], "bank_account_id": rent})),
        with(base("in", json!("10")), json!({"invoice_id": invoices[1], "bank_account_id": nobody})),
        with(base("in", json!("10")), json!({"invoice_id": invoices[1], "currency": "USD"})),
        with(base("in", json!("10")), json!({"invoice_id": invoices[1], "bill_id": bills[0]})),
        base("in", json!("10")),
        with(base("in", json!("10")), json!({"invoice_id": nobody})),
        with(base("in", json!("10")), json!({"invoice_id": imported})),
        json!({"direction": "both", "currency": "R", "paid_on": "x", "amount": "ten", "tender": "deposit"}),
        // Money out.
        with(base("out", json!("10")), json!({"bill_id": bills[0], "tender": "card"})),
        with(base("out", json!("100")), json!({"bill_id": bills[0]})),
        with(base("out", json!("90")), json!({"bill_id": bills[0]})),
        with(base("out", json!("1")), json!({"bill_id": bills[0]})),
        with(base("out", json!("33.33")), json!({"bill_id": bills[1], "currency": "USD", "fx_to_zar": "18.5"})),
        with(base("out", json!("33.33")), json!({"bill_id": bills[1], "currency": "USD", "fx_to_zar": "17.999999"})),
        with(base("out", json!("33.35")), json!({"bill_id": bills[1], "currency": " usd ", "fx_to_zar": 18.123456, "bank_account_id": cash})),
        with(base("out", json!("33.33")), json!({"bill_id": bills[1], "currency": "USD", "fx_to_zar": 0})),
        with(base("out", json!("1")), json!({"bill_id": bills[2], "currency": "USD"})),
        with(base("out", json!("1")), json!({"bill_id": bills[2], "currency": "EUR", "fx_to_zar": 20})),
        with(base("out", json!("0.05")), json!({"bill_id": bills[4], "currency": "USD", "fx_to_zar": 20})),
        with(base("out", json!("1")), json!({"bill_id": bills[4], "currency": "USD", "fx_to_zar": "0.001"})),
        with(base("out", json!("5")), json!({"bill_id": bills[3]})),
        with(base("out", json!("5")), json!({"bill_id": bills[5]})),
        with(base("out", json!("5")), json!({"bill_id": imported_bill, "currency": "USD", "fx_to_zar": 1})),
        with(base("out", json!("5")), json!({"bill_id": nobody})),
        with(base("out", json!("5")), json!({"bill_id": bills[0], "invoice_id": invoices[0]})),
        base("out", json!("5")),
    ]
    .into_iter()
    .enumerate()
    {
        made.push(walk.post(&owner, PAYMENTS, body, &format!("pay {index}")).await);
    }
    let split = |direction: &str, party: &str, amount: &str, rows: &[(&str, &str)]| {
        let rows: Vec<Value> = rows
            .iter()
            .map(|(id, amount)| json!({"document_id": id, "amount": amount}))
            .collect();
        with(
            base(direction, json!(amount)),
            json!({"party_id": party, "allocations": rows}),
        )
    };
    let (two, three) = (invoices[1].as_str(), invoices[2].as_str());
    let usd = |body: Value, fx: &str| with(body, json!({"currency": "USD", "fx_to_zar": fx}));
    let mut split_made = Vec::new();
    for (index, body) in [
        split("in", &ann, "100", &[(two, "60")]),
        split("in", &bob, "500", &[]),
        with(base("in", json!("25.5")), json!({"party_id": bob, "tender": "other"})),
        split("in", &ann, "10", &[(two, "6"), (two, "4")]),
        split("in", &ann, "10", &[(two, "6"), (three, "5")]),
        split("in", &ann, "10", &[(two, "6"), (three, "4")]),
        split("in", &ann, "10", &[(two, "0")]),
        split("in", &ann, "900", &[(two, "900")]),
        split("in", &away, "10", &[]),
        split("in", &nobody, "10", &[]),
        usd(split("in", &ann, "10", &[]), "18"),
        with(split("in", &ann, "10", &[]), json!({"invoice_id": two})),
        with(base("in", json!("10")), json!({"allocations": []})),
        usd(split("out", &steel, "43.33", &[(&bills[2], "33.33"), (&bills[4], "10")]), "18.777777"),
        split("out", &wood, "10", &[]),
        split("out", &wood, "10", &[(&bills[0], "5")]),
        usd(split("out", &wood, "1", &[(&bills[4], "1")]), "18"),
        usd(split("out", &steel, "1", &[(&bills[0], "1")]), "18"),
        usd(split("out", &steel, "0.01", &[(&bills[4], "0.01")]), "0.1"),
        split("out", &nobody, "1", &[(&bills[0], "1")]),
        with(base("in", json!("10")), json!({"party_id": ann, "allocations": vec![json!({"document_id": two, "amount": "1"}); 101]})),
        with(base("in", json!("25.5")), json!({"party_id": bob, "tender": "card"})),
    ]
    .into_iter()
    .enumerate()
    {
        split_made.push(walk.post(&owner, PAYMENTS, body, &format!("split {index}")).await);
    }

    // Money on account.
    let held = id(&split_made[0]);
    let apply = |invoice: &str, amount: &str, day: &str| json!({"invoice_id": invoice, "amount": amount, "applied_on": day});
    let path = format!("{PAYMENTS}/{held}/apply-on-account");
    let mut applied = Value::Null;
    for (index, body) in [
        apply(two, "40.01", "2026-10-06"),
        apply(two, "10", "2026-10-04"),
        apply(&invoices[3], "10", "2026-10-06"),
        apply(three, "10", "2026-10-06"),
        apply(two, "0.001", "2026-10-06"),
        apply(&nobody, "1", "2026-10-06"),
        apply(two, "15.50", "2026-10-06"),
        json!({}),
    ]
    .into_iter()
    .enumerate()
    {
        let answer = walk
            .post(&owner, &path, body, &format!("apply {index}"))
            .await;
        if answer["id"].is_string() {
            applied = answer;
        }
    }
    let allocations = applied["allocations"].as_array().unwrap();
    let moved = allocations.iter().find(|row| !row["applied_on"].is_null());
    let moved = id(moved.unwrap());
    let direct = allocations.iter().find(|row| row["applied_on"].is_null());
    let direct = id(direct.unwrap());
    let why = json!({"reason": " typed twice "});
    walk.post(
        &owner,
        &format!("{PAYMENTS}/{held}/void"),
        why.clone(),
        "void while applied",
    )
    .await;
    walk.print(&owner, &format!("{PAYMENTS}/{held}"), "print applied")
        .await;
    for allocation in [direct.as_str(), &nobody, "x", &moved, &moved] {
        let path = format!("{PAYMENTS}/{held}/allocations/{allocation}/reverse");
        walk.post(&owner, &path, Value::Null, "undo").await;
    }
    walk.post(
        &books,
        &path,
        apply(two, "5", "2026-10-07"),
        "books applies",
    )
    .await;
    walk.post(&till, &path, json!({}), "till applies").await;
    walk.get(
        &till,
        &format!("{INVOICES}/{two}"),
        "invoice after applying",
    )
    .await;

    // Voiding.
    let paid = id(&made[0]);
    let void = format!("{PAYMENTS}/{paid}/void");
    for body in [
        json!({}),
        json!({"reason": ""}),
        json!({"reason": "  "}),
        json!({"reason": "x".repeat(501)}),
        why.clone(),
        why.clone(),
    ] {
        walk.post(&owner, &void, body, "void").await;
    }
    walk.post(&till, &void, json!({}), "till voids").await;
    walk.post(
        &owner,
        &format!("{PAYMENTS}/{nobody}/void"),
        why.clone(),
        "void unknown",
    )
    .await;
    for payment in [
        &made[16],
        &made[20],
        &split_made[1],
        &split_made[13],
        &split_made[21],
    ] {
        let path = format!("{PAYMENTS}/{}/void", id(payment));
        walk.post(&owner, &path, why.clone(), "void another").await;
    }
    app.sql("UPDATE payments SET is_reconciled = true, reconciled_at = '2026-10-09T10:00:00' WHERE id = $1::uuid", &[&id(&made[1])]);
    let path = format!("{PAYMENTS}/{}/void", id(&made[1]));
    walk.post(&owner, &path, why.clone(), "void a reconciled one")
        .await;

    for record in made.iter().chain(&split_made) {
        if record["id"].is_string() {
            let is_split = record["allocations"] != json!([]);
            let what = if is_split { "print applied" } else { "print" };
            walk.print(&till, &format!("{PAYMENTS}/{}", id(record)), what)
                .await;
        }
    }
    walk.print(&owner, &format!("{PAYMENTS}/{nobody}"), "print unknown")
        .await;
    for query in [
        String::new(),
        "?limit=3&offset=2".into(),
        "?q=ann".into(),
        "?q=STEEL".into(),
        "?q=PAY-000_".into(),
        "?q=nothing".into(),
        format!("?invoice_id={two}"),
        format!("?bill_id={}", bills[2]),
        format!("?customer_id={ann}"),
        format!("?customer_id={ann}&invoice_id={}&q=ann", invoices[0]),
        "?invoice_id=x".into(),
    ] {
        walk.get(
            &till,
            &format!("{PAYMENTS}{query}"),
            &format!("list {}", query.len()),
        )
        .await;
    }
    walk.get(&till, "payments/summary", "summary").await;
    for query in ["?direction=in", "?direction=out", "?direction=up", ""] {
        let path = format!("payments/open-documents{query}");
        walk.get(&owner, &path, &format!("open documents {query}"))
            .await;
        walk.get(&till, &path, "till asks").await;
    }
    lock_period(&owner, "2026-10-01", "2026-10-05").await;
    let path = format!("{PAYMENTS}/{}/void", id(&made[7]));
    walk.post(&owner, &path, why, "void in a locked period")
        .await;
    walk.post(
        &owner,
        PAYMENTS,
        with(base("in", json!("1")), json!({"invoice_id": two})),
        "pay in a locked period",
    )
    .await;
    walk.books(&[INVOICE_ROWS, BILL_ROWS, PAYMENT_ROWS, ALLOCATION_ROWS]);
    walk.log.compare("billing_payments");
}

#[actix_web::test]
async fn bills_answer_as_python_did() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let till = app.sign_in("till@example.com").await;
    let books = app.sign_in("books@example.com").await;
    let mut walk = Walk::new(&app);
    let wood = supplier(&app, "Wood", "ZAR");
    let steel = supplier(&app, "Steel", "USD");
    let nobody = Uuid::nil().to_string();
    let order = insert(
        &app,
        "purchase_orders",
        json!({"po_number": "PO-0009", "supplier_id": steel, "status": "landed"}),
    );
    insert(
        &app,
        "landing_bills",
        json!({"po_id": order, "kind": "freight", "invoice_number": " FRT-1 ", "amount": 10, "currency": "ZAR", "pdf_storage_key": "x.pdf"}),
    );
    insert(
        &app,
        "accounts",
        json!({"code": "6000", "name": "Rent", "type": "expense", "is_system": false, "is_archived": false, "is_bank": false}),
    );
    insert(
        &app,
        "accounts",
        json!({"code": "6001", "name": "Old rent", "type": "expense", "is_system": false, "is_archived": true, "is_bank": false}),
    );
    walk.get(&till, "bills/accounts", "accounts").await;

    let body = |supplier: &str, reference: &str, lines: Value| json!({"supplier_id": supplier, "supplier_ref": reference, "issue_date": "2026-10-01", "currency": "ZAR", "lines": lines});
    let item = |qty: i64, unit: &str, extra: Value| {
        let mut line = json!({"description": "Wood", "qty": qty, "unit_amount": unit});
        let extra = extra.as_object().unwrap().clone();
        line.as_object_mut().unwrap().extend(extra);
        line
    };
    let with = |mut body: Value, extra: Value| {
        let extra = extra.as_object().unwrap().clone();
        body.as_object_mut().unwrap().extend(extra);
        body
    };
    let one = || json!([item(1, "100", json!({}))]);
    let mut made = Vec::new();
    for (index, body) in [
        body(&wood, "A-1", json!([item(3, "33.333", json!({})), item(1, "0.05", json!({"vat": "standard"})), item(2, "19.99", json!({"account_code": "6000", "vat": "standard"}))])),
        with(body(&steel, " F-1 ", json!([item(1, "33.33", json!({})), item(1, "33.33", json!({"account_code": "6000"})), item(1, "33.335", json!({"vat": "standard"}))])),
            json!({"currency": " usd", "fx_to_zar": "18.1234567", "notes": "  for stock ", "due_date": "2026-10-18"})),
        with(body(&wood, "D-1", one()), json!({"approval_status": "draft", "notes": "  "})),
        with(body(&wood, "W-1", one()), json!({"approval_status": "awaiting_approval", "due_date": "2026-10-10"})),
        with(body(&steel, "P-1", one()), json!({"currency": "USD", "fx_to_zar": 18, "purchase_order_id": order})),
        with(body(&wood, "frt-1", one()), json!({"purchase_order_id": order})),
        body(&wood, "  ", one()),
        body(&wood, "  ", one()),
        body(&wood, "BIG", json!([item(1, "1", json!({}))])),
    ]
    .into_iter()
    .enumerate()
    {
        made.push(walk.post(&owner, BILLS, body, &format!("create {index}")).await);
    }
    for (index, body) in [
        json!({}),
        json!([]),
        body(
            "x",
            "",
            json!([
                {},
                item(
                    0,
                    "0",
                    json!({"vat": "some", "account_code": "", "description": ""})
                ),
                item(1, "1", json!({"account_code": "12345678901234567"}))
            ]),
        ),
        with(
            body(&wood, "R-1", json!([])),
            json!({"currency": "R", "approval_status": "paid", "notes": "x".repeat(4001)}),
        ),
        with(body(&wood, "R-1", one()), json!({"due_date": "2026-09-30"})),
        body(&nobody, "R-1", one()),
        body(&wood, " a-1 ", one()),
        with(body(&wood, "R-1", one()), json!({"currency": "USD"})),
        with(
            body(&wood, "R-1", one()),
            json!({"currency": "USD", "fx_to_zar": "-1"}),
        ),
        body(&wood, "R-1", json!([item(1, "0.001", json!({}))])),
        body(
            &wood,
            "R-1",
            json!([
                item(1, "5", json!({"account_code": "9999"})),
                item(1, "5", json!({"account_code": "2100"}))
            ]),
        ),
        body(
            &wood,
            "R-1",
            json!([item(1, "5", json!({"account_code": "2100"}))]),
        ),
        body(
            &wood,
            "R-1",
            json!([item(1, "5", json!({"account_code": "6001"}))]),
        ),
        body(
            &wood,
            "R-1",
            json!([item(1, "5", json!({"account_code": "1100"}))]),
        ),
        with(
            body(&wood, "R-1", one()),
            json!({"purchase_order_id": nobody}),
        ),
        with(
            body(&wood, "R-1", one()),
            json!({"purchase_order_id": order}),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        walk.post(&owner, BILLS, body, &format!("refuse {index}"))
            .await;
    }
    walk.post(&till, BILLS, json!({}), "till may not").await;

    let draft = format!("{BILLS}/{}", id(&made[2]));
    for (index, change) in [
        json!({}),
        json!({"notes": " check "}),
        json!({"notes": null}),
        json!({"due_date": null}),
        json!({"due_date": "2026-09-30"}),
        json!({"issue_date": "2026-12-01"}),
        json!({"issue_date": null}),
        json!({"lines": null}),
        json!({"supplier_ref": null}),
        json!({"currency": null}),
        json!({"supplier_ref": "A-1"}),
        json!({"supplier_ref": "d-1"}),
        json!({"supplier_ref": "D-2", "issue_date": "2026-10-02", "due_date": "2026-11-02"}),
        json!({"currency": "USD"}),
        json!({"currency": "USD", "fx_to_zar": "18.5"}),
        json!({"fx_to_zar": null}),
        json!({"fx_to_zar": "19.00"}),
        json!({"currency": "USD", "lines": [item(2, "10.555", json!({"vat": "standard"})), item(1, "3", json!({"account_code": "6000"}))]}),
        json!({"currency": "ZAR", "fx_to_zar": "5"}),
        json!({"lines": [item(1, "0.001", json!({}))]}),
        json!({"lines": [item(1, "5", json!({"account_code": "nope"}))]}),
        json!({"purchase_order_id": order}),
        json!({"purchase_order_id": order, "supplier_ref": "FRT-1"}),
        json!({"supplier_ref": "D-3"}),
        json!({"purchase_order_id": null}),
        json!({"purchase_order_id": nobody}),
        json!({"lines": [], "supplier_ref": "", "notes": "x".repeat(4001)}),
        json!([]),
    ]
    .into_iter()
    .enumerate()
    {
        walk.patch(&owner, &draft, change, &format!("change {index}")).await;
    }
    let approved = format!("{BILLS}/{}", id(&made[0]));
    for (index, change) in [
        json!({"notes": "paid by card", "due_date": "2026-10-16"}),
        json!({"notes": "paid by card"}),
        json!({"supplier_ref": "A-2"}),
        json!({"lines": null}),
        json!({"purchase_order_id": null}),
        json!({"due_date": "2026-09-01"}),
    ]
    .into_iter()
    .enumerate()
    {
        walk.patch(
            &owner,
            &approved,
            change,
            &format!("change approved {index}"),
        )
        .await;
    }
    walk.patch(&till, &approved, json!({}), "till changes")
        .await;

    for (bill, action) in [
        (&approved, "submit"),
        (&approved, "approve"),
        (&draft, "void"),
        (&draft, "submit"),
        (&draft, "submit"),
        (&draft, "archive"),
        (&draft, "archive"),
        (&draft, "approve"),
        (&draft, "submit"),
        (&draft, "restore"),
        (&draft, "restore"),
        (&approved, "archive"),
        (&approved, "restore"),
    ] {
        walk.post(&owner, &format!("{bill}/{action}"), Value::Null, action)
            .await;
    }
    walk.post(
        &till,
        &format!("{draft}/approve"),
        Value::Null,
        "till approves",
    )
    .await;
    // An archived draft gives its reference back, and cannot return while another has it.
    walk.post(&owner, &format!("{draft}/archive"), Value::Null, "archive")
        .await;
    walk.post(
        &owner,
        BILLS,
        body(&wood, "D-3", one()),
        "takes the reference",
    )
    .await;
    walk.post(&owner, &format!("{draft}/restore"), Value::Null, "restore")
        .await;
    walk.delete(&till, &draft, "till discards").await;
    walk.delete(&owner, &draft, "discard").await;
    walk.delete(&owner, &draft, "discard again").await;
    walk.delete(&owner, &approved, "discard an approved one")
        .await;
    let waiting = format!("{BILLS}/{}", id(&made[3]));
    walk.get(&till, "bills/summary", "summary").await;
    walk.post(
        &books,
        &format!("{waiting}/approve"),
        Value::Null,
        "books approves",
    )
    .await;

    // Paid bills.
    let last = id(&made[8]);
    let pay = json!({"direction": "out", "bill_id": last, "amount": "0.40", "currency": "ZAR", "paid_on": "2026-10-05"});
    let payment = walk.post(&owner, PAYMENTS, pay, "part paid").await;
    let last = format!("{BILLS}/{last}");
    for action in ["void", "archive"] {
        walk.post(&owner, &format!("{last}/{action}"), Value::Null, action)
            .await;
    }
    walk.post(
        &owner,
        &format!("{PAYMENTS}/{}/void", id(&payment)),
        json!({"reason": "wrong"}),
        "void its payment",
    )
    .await;
    for action in ["void", "void", "archive", "restore", "approve"] {
        walk.post(&owner, &format!("{last}/{action}"), Value::Null, action)
            .await;
    }
    walk.patch(&owner, &last, json!({}), "change a void one")
        .await;

    // Files.
    let bill = id(&made[4]);
    for file in [
        ("invoice.pdf", PDF),
        ("photo.exe", PNG),
        ("empty.pdf", b"".as_slice()),
        ("text.pdf", b"plain"),
        ("  ", PDF),
    ] {
        walk.attach(&owner, &bill, file).await;
    }
    let long = format!("{}.pdf", "n".repeat(300));
    let listed = walk.attach(&owner, &bill, (&long, PDF)).await;
    let mut large = PDF.to_vec();
    large.resize(8 * 1024 * 1024 + 1, b' ');
    walk.attach(&owner, &bill, ("large.pdf", &large)).await;
    walk.attach(&till, &bill, ("invoice.pdf", PDF)).await;
    walk.attach(&owner, &nobody, ("invoice.pdf", PDF)).await;
    let nothing = owner.request(Method::POST, &format!("/api/v1/bills/{bill}/attachments"));
    let nothing = nothing.multipart(&[("note", "x")], &[]).send().await;
    walk.answered("attach nothing", &nothing);
    let file = |index: usize| {
        format!(
            "{BILLS}/{bill}/attachments/{}",
            id(&listed["attachments"][index])
        )
    };
    for index in 0..listed["attachments"].as_array().unwrap().len() {
        let answer = till.get(&format!("/api/v1/{}", file(index))).await;
        let headers = json!([
            answer.header("content-type"),
            answer.header("content-disposition"),
            answer.text()
        ]);
        walk.note("download", headers);
    }
    walk.delete(&till, &file(0), "till removes").await;
    walk.delete(&owner, &file(0), "remove").await;
    walk.delete(&owner, &file(0), "remove again").await;
    walk.get(&owner, &file(0), "download a removed one").await;
    app.sql(
        "UPDATE bills SET pdf_storage_key = storage_key FROM bill_attachments a
         WHERE a.bill_id = bills.id AND a.id = $1::uuid",
        &[&id(&listed["attachments"][1])],
    );
    walk.delete(&owner, &file(1), "remove the one on the bill")
        .await;
    app.sql(
        "UPDATE bills SET pdf_storage_key = 'tenants/x/bills/old.JPG' WHERE id = $1::uuid",
        &[&bill],
    );
    let old = walk
        .get(&till, &format!("{BILLS}/{bill}"), "an old file")
        .await;
    let old = id(&old["attachments"][0]);
    walk.delete(
        &owner,
        &format!("{BILLS}/{bill}/attachments/{old}"),
        "remove an old file",
    )
    .await;

    let imported = imported_bill(&app, "CB-1", &wood, "SUP-9", 1);
    let imported = format!("{BILLS}/{imported}");
    walk.get(&till, &imported, "imported").await;
    for action in ["submit", "approve", "void", "archive", "restore"] {
        walk.post(
            &owner,
            &format!("{imported}/{action}"),
            Value::Null,
            "imported",
        )
        .await;
    }
    walk.patch(&owner, &imported, json!({}), "change imported")
        .await;
    walk.delete(&owner, &imported, "discard imported").await;
    for path in [&nobody, "x"] {
        walk.get(&owner, &format!("{BILLS}/{path}"), "unknown")
            .await;
        walk.post(
            &owner,
            &format!("{BILLS}/{path}/approve"),
            Value::Null,
            "approve unknown",
        )
        .await;
    }
    for query in [
        "",
        "?limit=2&offset=1",
        "?q=steel",
        "?q=f-1",
        "?q=BILL-000_",
        "?q=CB",
        "?limit=x",
    ] {
        walk.get(&till, &format!("{BILLS}{query}"), &format!("list {query}"))
            .await;
    }
    walk.get(&till, "bills/summary", "summary").await;
    lock_period(&owner, "2026-07-01", "2026-07-31").await;
    let early = with(
        body(&wood, "L-1", one()),
        json!({"issue_date": "2026-07-09"}),
    );
    walk.post(&owner, BILLS, early.clone(), "locked period")
        .await;
    let early = with(early, json!({"approval_status": "draft"}));
    let early = walk.post(&owner, BILLS, early, "a draft may").await;
    walk.post(
        &owner,
        &format!("{BILLS}/{}/approve", id(&early)),
        Value::Null,
        "approve in a locked period",
    )
    .await;
    lock_period(&owner, "2026-10-01", "2026-10-31").await;
    walk.post(
        &owner,
        &format!("{waiting}/void"),
        Value::Null,
        "void in a locked period",
    )
    .await;
    walk.books(&[BILL_ROWS, BILL_LINE_ROWS, PAYMENT_ROWS]);
    walk.log.compare("billing_bills");
}

/// A Python bug that is live in production, ported as it is: `STAMP_COLOURS` in
/// `app/services/document_pdf.py` has no "Credited", so a fully credited invoice does not print
/// while the template's paid stamp is on, which it is by default. Once Leo decides to fix it,
/// give the stamp a colour in `infrastructure/pdf/document.rs` and expect 200 here and in
/// `fixtures/billing_credit_notes.json`.
#[actix_web::test]
async fn python_bug_a_fully_credited_invoice_does_not_print_with_the_paid_stamp_on() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let ann = customer(&app, "Ann", json!({}));
    let body =
        json!({"customer_id": ann, "issue_date": "2026-10-01", "lines": [line("Desk", 1, "100")]});
    let invoice = owner.post("/api/v1/invoices", body).await.expect(201);
    let path = format!("/api/v1/invoices/{}/pdf", id(&invoice));
    assert_eq!(owner.get(&path).await.status(), 200);
    let credit = json!({"invoice_id": invoice["id"]});
    owner.post("/api/v1/credit-notes", credit).await.expect(201);

    assert_eq!(owner.get(&path).await.status(), 500);

    let template = "/api/v1/settings/document-template";
    let no_stamp = json!({"paid_stamp": false});
    owner.put(template, no_stamp).await.expect(200);
    assert_eq!(owner.get(&path).await.status(), 200);
}

/// Another one: the API takes the payment method "other", and the database's
/// `ck_payments_tender` does not. Nothing is recorded. Allowing it needs a migration.
#[actix_web::test]
async fn python_bug_a_payment_by_other_means_is_a_500() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let ann = customer(&app, "Ann", json!({}));
    let body = |payment: Value| json!({"customer_id": ann, "issue_date": "2026-10-01", "lines": [line("Desk", 1, "100")], "payment": payment});
    let paid = body(json!({"tender": "other", "paid_on": "2026-10-01"}));
    let answer = owner.post("/api/v1/invoices", paid).await;
    assert_eq!(answer.status(), 500);
    assert_eq!(owner.get("/api/v1/invoices").await.json()["total"], 0);
    let invoice = owner.post("/api/v1/invoices", body(Value::Null)).await;
    let payment = json!({"direction": "in", "invoice_id": invoice.expect(201)["id"], "amount": "1",
        "currency": "ZAR", "paid_on": "2026-10-01", "tender": "other"});
    let answer = owner.post("/api/v1/payments", payment.clone()).await;
    assert_eq!(answer.status(), 500);
    let mut by_card = payment;
    by_card["tender"] = json!("card");
    owner.post("/api/v1/payments", by_card).await.expect(201);
}
