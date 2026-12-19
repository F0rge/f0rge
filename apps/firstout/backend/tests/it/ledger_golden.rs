//! The refusals, formats and orders of the ledger routes that Python's own tests leave open.
//!
//! Each test sends a list of requests and compares every status and body with what the Python
//! app answered, kept in `fixtures/<name>.json`. IDs are numbered in order of
//! appearance and times are blanked.

use std::{collections::HashMap, fs, path::PathBuf};

use actix_web::http::Method;
use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::support::{
    Client, Response, TestApp,
    factories::{
        ledger::{
            account_ids, create_books_period, foreign_books_period, id_of, manual_body, post_empty,
            system_entry,
        },
        roles::create_role,
    },
};

#[derive(Default)]
pub(crate) struct Transcript {
    steps: Vec<Value>,
    ids: HashMap<Uuid, usize>,
}

impl Transcript {
    pub(crate) fn add(&mut self, what: &str, response: &Response) {
        let text = response.text();
        let body = serde_json::from_str(&text).unwrap_or(Value::String(text));
        let body = self.plain(body);
        self.steps
            .push(json!({"step": what, "status": response.status(), "body": body}));
    }

    /// Something other than an answer, such as rows or the text of a PDF.
    pub(crate) fn note(&mut self, what: &str, value: Value) {
        let value = self.plain(value);
        self.steps.push(json!({"step": what, "value": value}));
    }

    fn plain(&mut self, value: Value) -> Value {
        match value {
            Value::Object(fields) => {
                let mut fields: Vec<(String, Value)> = fields.into_iter().collect();
                fields.sort_by(|one, other| one.0.cmp(&other.0));
                let fields = fields.into_iter();
                let fields = fields.map(|(name, value)| (name, self.plain(value)));
                Value::Object(fields.collect::<Map<_, _>>())
            }
            Value::Array(items) => items.into_iter().map(|item| self.plain(item)).collect(),
            Value::String(text) => {
                if let Ok(id) = text.parse::<Uuid>() {
                    let next = self.ids.len() + 1;
                    return format!("<id {}>", self.ids.entry(id).or_insert(next)).into();
                }
                let is_time = text.len() >= 19 && text.parse::<chrono::NaiveDateTime>().is_ok();
                if is_time { "<time>" } else { &text }.into()
            }
            other => other,
        }
    }

    /// `LEDGER_GOLDEN=write` with `FO_BRIDGE=1` records Python's answers instead.
    #[track_caller]
    pub(crate) fn compare(self, name: &str) {
        let file = format!("tests/it/fixtures/{name}.json");
        let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(file);
        if std::env::var("LEDGER_GOLDEN").is_ok_and(|mode| mode == "write") {
            let lines: Vec<String> = self.steps.iter().map(Value::to_string).collect();
            fs::write(file, format!("[\n{}\n]\n", lines.join(",\n"))).unwrap();
            return;
        }
        let expected: Vec<Value> =
            serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();
        for (mine, python) in self.steps.iter().zip(&expected) {
            assert_eq!(mine, python, "{}", python["step"]);
        }
        assert_eq!(self.steps.len(), expected.len());
    }
}

#[actix_web::test]
async fn accounts_and_category_maps_answer_as_python_did() {
    const ACCOUNTS: &str = "/api/v1/accounts";
    const MAPS: &str = "/api/v1/category-maps";
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let mut log = Transcript::default();

    log.add("chart", &owner.get(ACCOUNTS).await);
    log.add("options", &owner.get("/api/v1/accounts/options").await);
    let mut ids = Vec::new();
    for body in [
        json!({"code": "6000", "name": "Rent", "type": "expense"}),
        json!({"code": "1160", "name": "Savings", "type": "asset", "is_bank": true}),
        json!({"code": "2400", "name": "Loan", "type": "liability", "tax_treatment": "vat15"}),
        json!({"code": "3100", "name": "Capital", "type": "equity", "tax_treatment": null}),
    ] {
        let created = owner.post(ACCOUNTS, body).await;
        log.add("create", &created);
        ids.push(id_of(&created.expect(201)).to_owned());
    }
    for body in [
        json!({"code": "6000", "name": "Again", "type": "income", "is_bank": true}),
        json!({"code": "7000", "name": "Bank?", "type": "income", "is_bank": true}),
        json!({"code": "", "name": "", "type": "cash", "is_bank": "maybe"}),
        json!({"code": "12345678901234567"}),
    ] {
        log.add("create refused", &owner.post(ACCOUNTS, body).await);
    }
    let (rent, bank) = (
        format!("{ACCOUNTS}/{}", ids[0]),
        format!("{ACCOUNTS}/{}", ids[1]),
    );
    for (path, body) in [
        (&rent, json!({"name": "Shop rent", "tax_treatment": "none"})),
        (&rent, json!({"name": null, "is_bank": null})),
        (&rent, json!({})),
        (&rent, json!({"is_bank": true, "name": "Lost"})),
        (&rent, json!({"name": ""})),
        (&rent, json!({"is_archived": true})),
        (&rent, json!({"is_archived": true})),
        (&rent, json!({"is_archived": false})),
        (&bank, json!({"is_bank": false, "is_archived": false})),
    ] {
        log.add(&format!("change {body}"), &owner.patch(path, body).await);
    }
    let nobody = format!("{ACCOUNTS}/{}", Uuid::nil());
    log.add("unknown", &owner.patch(&nobody, json!({})).await);
    log.add(
        "not an ID",
        &owner.patch("/api/v1/accounts/x", json!([])).await,
    );
    log.add("chart after", &owner.get(ACCOUNTS).await);

    let map = |category: &str, sales: &str| {
        json!({"category": category, "sales_code": sales, "cogs_code": "5010",
               "stock_adj_code": "5110", "count_var_code": "5210"})
    };
    log.add("maps", &owner.get(MAPS).await);
    for body in [
        map("SEATING", "4010"),
        map("SEATING", "4020"),
        map("Lamps", "4000"),
        map("Lamps", "9999"),
        map("", "40000000000000000"),
        json!({"category": "Lamps"}),
    ] {
        log.add("set map", &owner.put(MAPS, body).await);
    }
    log.add("maps after", &owner.get(MAPS).await);
    log.compare("ledger_accounts");
}

#[actix_web::test]
async fn journals_answer_as_python_did() {
    const JOURNALS: &str = "/api/v1/journals";
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let accounts = account_ids(&owner).await;
    let mut log = Transcript::default();
    let entry = |memo: Value, date: &str, status: &str, lines: &[(&str, &str, &str)]| {
        let lines: Vec<Value> = lines
            .iter()
            .map(|(code, debit, credit)| {
                let id = accounts.get(*code).cloned();
                let id = id.unwrap_or_else(|| Uuid::nil().to_string());
                json!({"account_id": id, "debit_zar": debit, "credit_zar": credit})
            })
            .collect();
        json!({"entry_date": date, "memo": memo, "status": status, "lines": lines})
    };
    let pair = [("5000", "10.005", "0"), ("1100", "0", "10.01")];
    let three = [
        ("4000", "0", "30"),
        ("1100", "25.5", "0"),
        ("2200", "4.5", "0"),
    ];

    for body in [
        entry(json!("100% rent"), "2026-09-01", "draft", &pair),
        entry(Value::Null, "2026-09-03", "posted", &three),
        entry(json!("a_b"), "2026-09-03", "posted", &pair),
        entry(
            json!("stock"),
            "2026-08-01",
            "posted",
            &[("1300", "5", "0"), ("2100", "0", "5")],
        ),
    ] {
        log.add("create", &owner.post(JOURNALS, body).await);
    }
    for body in [
        entry(json!("x"), "2026-09-01", "voided", &pair),
        entry(
            json!("x"),
            "2026-09-01",
            "draft",
            &[("5000", "1", "1"), ("1100", "0", "1")],
        ),
        entry(
            json!("x"),
            "2026-09-01",
            "draft",
            &[("5000", "-1", "0"), ("1100", "0", "-1")],
        ),
        entry(
            json!("x"),
            "2026-09-01",
            "draft",
            &[("5000", "0.004", "0"), ("1100", "0", "0.004")],
        ),
        entry(
            json!("x"),
            "2026-09-01",
            "draft",
            &[("5000", "2", "0"), ("1100", "0", "1")],
        ),
        entry(
            json!("x"),
            "2026-09-01",
            "draft",
            &[("nope", "1", "0"), ("1100", "0", "1")],
        ),
        entry(json!("x"), "2026-09-01", "draft", &[("1100", "1", "0")]),
        entry(json!("x".repeat(513)), "2026-13-01", "open", &pair),
        json!({"lines": [{}, {"account_id": "x", "debit_zar": "abc"}], "source": "y".repeat(65)}),
        json!({"entry_date": "2026-09-01", "lines": [{"account_id": accounts["1100"]}, {"account_id": accounts["5000"]}]}),
    ] {
        log.add("create refused", &owner.post(JOURNALS, body).await);
    }
    for query in [
        "",
        "?limit=2",
        "?limit=2&offset=1",
        "?offset=9",
        "?q=%25",
        "?q=100%25",
        "?q=a_b",
        "?q=JE-0002",
        "?q=%20RENT%20",
        "?q=__-0001",
        "?q=none",
        "?limit=0&offset=-1",
        "?limit=101",
        "?limit=x",
    ] {
        log.add(
            &format!("list {query}"),
            &owner.get(&format!("{JOURNALS}{query}")).await,
        );
    }

    // Numbered 1 to 4 above. Find them again by number.
    let listed = owner.get(JOURNALS).await.expect(200);
    let path = |number: &str| {
        let items = listed["items"].as_array().unwrap();
        let found = items.iter().find(|item| item["journal_number"] == number);
        format!("{JOURNALS}/{}", id_of(found.unwrap()))
    };
    let (draft, posted) = (path("JE-0001"), path("JE-0002"));
    log.add("read draft", &owner.get(&draft).await);
    log.add(
        "void a draft",
        &post_empty(&owner, &format!("{draft}/void")).await,
    );
    log.add(
        "post a posted one",
        &post_empty(&owner, &format!("{posted}/post")).await,
    );
    let edit = |date: &str, lines: &[(&str, &str, &str)]| {
        let mut body = entry(Value::Null, date, "draft", lines);
        body.as_object_mut().unwrap().remove("status");
        body
    };
    log.add(
        "edit",
        &owner.patch(&draft, edit("2026-09-02", &three)).await,
    );
    log.add(
        "edit to the same",
        &owner.patch(&draft, edit("2026-09-02", &three)).await,
    );
    log.add(
        "edit out of balance",
        &owner.patch(&draft, edit("2026-09-02", &three[..2])).await,
    );
    log.add(
        "edit without lines",
        &owner.patch(&draft, json!({"lines": []})).await,
    );
    log.add(
        "edit a posted one",
        &owner.patch(&posted, edit("2026-09-02", &pair)).await,
    );

    // An archived account takes no new posting, but a reversal still uses it.
    let spare = json!({"code": "6000", "name": "Rent", "type": "expense"});
    let spare = owner.post("/api/v1/accounts", spare).await.expect(201);
    let line = |debit: &str, credit: &str, id: &str| json!({"account_id": id, "debit_zar": debit, "credit_zar": credit});
    let use_spare = |status: &str, debit: &str, credit: &str| {
        json!({"entry_date": "2026-09-05", "status": status, "lines": [
            line(debit, credit, id_of(&spare)), line(credit, debit, &accounts["1100"])]})
    };
    let first = owner
        .post(JOURNALS, use_spare("posted", "7", "0"))
        .await
        .expect(201);
    let second = owner
        .post(JOURNALS, use_spare("posted", "0", "7"))
        .await
        .expect(201);
    let waiting = owner
        .post(JOURNALS, use_spare("draft", "3", "0"))
        .await
        .expect(201);
    let archive = format!("/api/v1/accounts/{}", id_of(&spare));
    log.add(
        "archive at zero",
        &owner.patch(&archive, json!({"is_archived": true})).await,
    );
    let waiting = format!("{JOURNALS}/{}", id_of(&waiting));
    log.add(
        "post to archived",
        &post_empty(&owner, &format!("{waiting}/post")).await,
    );
    log.add(
        "draft on archived",
        &owner.post(JOURNALS, use_spare("draft", "1", "0")).await,
    );

    // A bank line matched to a voided journal goes back to the queue.
    let (import, bank_line) = (Uuid::new_v4().to_string(), Uuid::new_v4().to_string());
    app.sql(
        "INSERT INTO bank_imports (id, filename, line_count, account_id, created_at, updated_at)
         VALUES ($1::uuid, 'bank.csv', 1, $2::uuid, now(), now())",
        &[&import, &accounts["1100"]],
    );
    app.sql(
        "INSERT INTO bank_import_lines
         (id, import_id, transaction_date, description, amount_zar, matched_journal_id, created_at, updated_at)
         VALUES ($1::uuid, $2::uuid, '2026-09-05', 'Rent', -7, $3::uuid, now(), '2026-01-01')",
        &[&bank_line, &import, id_of(&first)],
    );
    let voided = post_empty(&owner, &format!("{JOURNALS}/{}/void", id_of(&first))).await;
    log.add("void on archived", &voided);
    let voided = voided.expect(200);
    let reversal = format!("{JOURNALS}/{}", voided["voided_by_id"].as_str().unwrap());
    log.add("reversal", &owner.get(&reversal).await);
    log.add(
        "void twice",
        &post_empty(&owner, &format!("{JOURNALS}/{}/void", id_of(&first))).await,
    );
    let matched = app.value(
        "SELECT jsonb_build_array(matched_journal_id, updated_at > '2026-02-01') AS value
         FROM bank_import_lines WHERE id = $1::uuid",
        &[&bank_line],
    );
    assert_eq!(matched, json!([null, true]));

    let lines = [("1100", "9.00", "0"), ("1200", "0", "9.00")];
    let system = system_entry(&app, "payment", "Payment PAY-0001", &lines, "2026-09-06");
    let system = format!("{JOURNALS}/{system}");
    log.add("system journal", &owner.get(&system).await);
    log.add(
        "void a system journal",
        &post_empty(&owner, &format!("{system}/void")).await,
    );

    let period = create_books_period(&owner, "2026-09-01", "2026-09-30").await;
    let lock = format!("/api/v1/books-periods/{}/lock", id_of(&period));
    post_empty(&owner, &lock).await.expect(200);
    log.add(
        "post in locked month",
        &post_empty(&owner, &format!("{draft}/post")).await,
    );
    log.add(
        "void in locked month",
        &post_empty(&owner, &format!("{posted}/void")).await,
    );
    log.add(
        "edit into locked month",
        &owner.patch(&draft, edit("2026-09-30", &three[..2])).await,
    );
    log.add(
        "edit out of locked month",
        &owner.patch(&draft, edit("2026-10-01", &three)).await,
    );
    log.add("delete", &owner.delete(&draft).await);
    log.add("delete again", &owner.delete(&draft).await);
    log.add("delete a posted one", &owner.delete(&posted).await);

    // Without stock.cost.view: no journal on Inventory, except a supplier bill.
    let lines = [("1300", "8.00", "0"), ("2100", "0", "8.00")];
    let bill = system_entry(&app, "bill", "Supplier bill", &lines, "2026-07-01");
    create_role(&owner, "Clerk", &["books.mutate"]).await;
    let clerk = app.staff("clerk@example.com", "clerk").await;
    log.add("clerk lists", &clerk.get(JOURNALS).await);
    log.add(
        "clerk searches",
        &clerk.get(&format!("{JOURNALS}?q=stock")).await,
    );
    log.add(
        "clerk reads a bill",
        &clerk.get(&format!("{JOURNALS}/{bill}")).await,
    );
    let stock = path("JE-0004");
    log.add(
        "clerk edits stock",
        &clerk.patch(&stock, edit("2026-10-01", &pair)).await,
    );
    log.add("clerk deletes stock", &clerk.delete(&stock).await);

    let events = |kind: &str, id: &str| {
        format!("/api/v1/books-events?document_type={kind}&document_id={id}")
    };
    for id in [id_of(&first), id_of(&second)] {
        log.add("history", &owner.get(&events("journal", id)).await);
    }
    app.sql(
        "INSERT INTO books_events (id, document_type, document_id, action, actor_user_id, note, created_at)
         SELECT gen_random_uuid(), 'bill', $1::uuid, 'updated', u.id, 'n', now()
         FROM (SELECT NULL::uuid AS id) u",
        &[&bill],
    );
    log.add(
        "history without actor",
        &owner.get(&events("bill", &bill)).await,
    );
    log.add("other type", &owner.get(&events("invoice", &bill)).await);
    log.add("bad history query", &owner.get(&events("quote", "x")).await);
    log.add("no history query", &owner.get("/api/v1/books-events").await);
    log.add("balances", &owner.get("/api/v1/accounts").await);
    log.compare("ledger_journals");
}

#[actix_web::test]
async fn books_periods_answer_as_python_did() {
    const PERIODS: &str = "/api/v1/books-periods";
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let other = app.add_team("other");
    foreign_books_period(&app, other, "2026-01-01", "2026-12-31");
    let mut log = Transcript::default();
    let dates = |from: &str, to: &str| json!({"period_from": from, "period_to": to});

    log.add("none", &owner.get(PERIODS).await);
    let mut ids = Vec::new();
    for (from, to) in [("2026-02-10", "2026-02-20"), ("2026-04-01", "2026-04-30")] {
        let created = owner.post(PERIODS, dates(from, to)).await;
        log.add("create", &created);
        ids.push(format!("{PERIODS}/{}", id_of(&created.expect(201))));
    }
    for body in [
        dates("2026-02-20", "2026-02-25"),
        dates("2026-03-02", "2026-03-01"),
        dates("2026-02-30", "soon"),
        json!({}),
    ] {
        log.add("create refused", &owner.post(PERIODS, body).await);
    }
    let (first, second) = (&ids[0], &ids[1]);
    let reason = |text: &str| json!({"reason": text});
    log.add(
        "reopen an open one",
        &owner.patch(&format!("{first}/reopen"), reason("x")).await,
    );
    let reopen = format!("{first}/reopen");
    log.add(
        "reopen an open one",
        &owner.post(&reopen, reason("x")).await,
    );
    log.add("lock", &post_empty(&owner, &format!("{first}/lock")).await);
    log.add(
        "lock twice",
        &post_empty(&owner, &format!("{first}/lock")).await,
    );
    for text in ["", "  ", &"x".repeat(513)] {
        log.add("reopen badly", &owner.post(&reopen, reason(text)).await);
    }
    log.add("reopen", &owner.post(&reopen, reason("  Late bill ")).await);
    log.add("detail", &owner.get(first).await);
    post_empty(&owner, &format!("{second}/lock"))
        .await
        .expect(200);

    let through = format!("{PERIODS}/lock-through");
    for (from, to) in [
        ("2026-02-01", "2026-02-27"),
        ("2026-02-02", "2026-02-28"),
        ("2026-03-01", "2026-02-28"),
        ("2026-01-01", "2027-01-31"),
        ("2026-02-01", "2026-05-31"),
        ("2026-02-01", "2026-05-31"),
    ] {
        log.add(
            &format!("lock through {from} {to}"),
            &owner.post(&through, dates(from, to)).await,
        );
    }
    owner
        .post(PERIODS, dates("2026-06-15", "2026-07-15"))
        .await
        .expect(201);
    log.add(
        "lock through a crossing one",
        &owner
            .post(&through, dates("2026-06-01", "2026-06-30"))
            .await,
    );
    log.add("list", &owner.get(PERIODS).await);
    log.add("detail", &owner.get(first).await);
    log.add(
        "unknown",
        &owner.get(&format!("{PERIODS}/{}", Uuid::nil())).await,
    );

    let books = app.sign_in("books@example.com").await;
    log.add(
        "books may not reopen",
        &books.post(&format!("{second}/reopen"), reason("x")).await,
    );
    log.compare("ledger_periods");
}

#[actix_web::test]
async fn journal_imports_answer_as_python_did() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let mut log = Transcript::default();
    const HEADER: &str = "Date,Narration,Account,Debit,Credit\n";
    let good = format!(
        "{HEADER}2026-09-01,Pay,5000,\"1 234,50\",\n01/09/2026,,1100,,R 1 234.50\n\
         2026-09-15,Mid month,5000,10.005,0\n15-9-2026,,1100,,\"10,00\",\n"
    );
    let files: [(&str, Vec<u8>); 12] = [
        ("empty", b"".to_vec()),
        ("not text", b"Date\xff".to_vec()),
        ("no columns", b"Date,Narration,Code\n".to_vec()),
        ("header only", HEADER.into()),
        ("carriage returns only", b"Date,Narration,Account,Debit,Credit\r2026-09-01,x,5000,1,\r".to_vec()),
        (
            "every problem",
            "\u{feff}\"Transaction  Date\", MEMO ,Account Code,Debit Amount,Credit Amount\r\n\
                 2026-02-30,SimplePay import,9999,1 00,50\r\n\r\n ,, , ,\r\n,\"two\nlines\",,,\r\n\
                 2026/9/1,Second,9999,(5),-1\r\n2026-09-01,short\r\n1-9-26,x,5000,1e3,12\u{a0}345.678\r\n"
            .into(),
        ),
        ("one line", format!("{HEADER}2026-09-01,x,5000,1,\n").into()),
        (
            "two dates",
            format!("{HEADER}2026-10-31,b,5000,1,\n2026-09-01,a,5000,1,\n2026-09-01,,1100,,2").into(),
        ),
        ("open quote", format!("{HEADER}2026-09-01,x,5000,1,\n\"2026-09-01,x,1100,,1\n").into()),
        ("no dates", format!("{HEADER},x,5000,1,\n,x,1100,,1\n").into()),
        ("good", good.clone().into()),
        ("same month again", good.into()),
    ];
    for (name, csv) in &files {
        for action in ["preview", "commit"] {
            let answer = send_file(&owner, action, "file", csv).await;
            log.add(&format!("{action} {name}"), &answer);
        }
    }
    let one = format!("{HEADER}2026-09-30,x,5000,1,\n2026-09-30,x,1100,,1\n");
    log.add(
        "one date again",
        &send_file(&owner, "commit", "file", one.as_bytes()).await,
    );
    log.add("no file", &send_file(&owner, "preview", "csv", b"x").await);
    let text = owner
        .request(Method::POST, "/api/v1/journal-imports/preview")
        .multipart(&[("file", "text")], &[]);
    log.add("text for a file", &text.send().await);

    let period = create_books_period(&owner, "2026-11-01", "2026-11-30").await;
    let lock = format!("/api/v1/books-periods/{}/lock", id_of(&period));
    post_empty(&owner, &lock).await.expect(200);
    let locked = format!("{HEADER}2026-11-30,x,5000,1,\n2026-11-30,x,1100,,1\n");
    log.add(
        "locked month",
        &send_file(&owner, "commit", "file", locked.as_bytes()).await,
    );
    owner
        .patch(
            &format!("/api/v1/accounts/{}", account_ids(&owner).await["6100"]),
            json!({"name": "FX"}),
        )
        .await
        .expect(200);
    log.add("journals", &owner.get("/api/v1/journals").await);
    let till = app.sign_in("till@example.com").await;
    log.add(
        "till may not",
        &send_file(&till, "preview", "csv", b"x").await,
    );
    log.compare("ledger_imports");
}

async fn send_file(client: &Client, action: &str, field: &str, csv: &[u8]) -> Response {
    client
        .request(Method::POST, &format!("/api/v1/journal-imports/{action}"))
        .multipart(&[], &[(field, "pay.csv", "text/csv", csv)])
        .send()
        .await
}

/// Two facts no answer shows: an edit that changes nothing writes nothing, and a chart the
/// caller reads costs the same whatever its size.
#[actix_web::test]
async fn unchanged_rows_are_not_written() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let accounts = account_ids(&owner).await;
    app.take_statements();
    let path = format!("/api/v1/accounts/{}", accounts["1100"]);
    let bank = owner
        .patch(&path, json!({"name": "Bank", "is_bank": true}))
        .await
        .expect(200);
    assert_eq!(bank["created_at"], bank["updated_at"]);
    let seating = json!({"category": "Seating", "sales_code": "4010", "cogs_code": "5010",
                         "stock_adj_code": "5110", "count_var_code": "5210"});
    owner
        .put("/api/v1/category-maps", seating)
        .await
        .expect(200);
    let written = app.take_statements();
    assert!(
        !written.iter().any(|sql| sql.starts_with("UPDATE")),
        "{written:#?}"
    );

    let mut counts = Vec::new();
    for _ in 0..2 {
        for _ in 0..3 {
            let body = manual_body(&accounts, "posted");
            owner.post("/api/v1/journals", body).await.expect(201);
        }
        app.take_statements();
        owner.get("/api/v1/journals").await.expect(200);
        owner.get("/api/v1/accounts").await.expect(200);
        counts.push(app.take_statements().len());
    }
    assert_eq!(counts[0], counts[1]);
}

/// What another request commits while ours waits for the row counts: Python reads again under
/// the lock (`with_for_update`, `populate_existing`).
#[actix_web::test]
async fn locked_rows_are_read_as_they_are_now() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let accounts = account_ids(&owner).await;
    let post = |journal: &Value| format!("/api/v1/journals/{}/post", id_of(journal));
    let draft = || manual_body(&accounts, "draft");
    let first = owner.post("/api/v1/journals", draft()).await.expect(201);
    let second = owner.post("/api/v1/journals", draft()).await.expect(201);

    // `overtake` wants a 200, so it gets one after the answer that matters.
    let overtaken = async |change: &str, path: &str| {
        let mut late = None;
        let request = async {
            late = Some(post_empty(&owner, path).await);
            owner.get("/api/v1/books-periods").await
        };
        app.overtake(change, request).await;
        let late = late.unwrap();
        (late.status(), late.detail())
    };

    let posted = "UPDATE journal_entries SET status = 'posted' WHERE journal_number = 'JE-0001'";
    assert_eq!(
        overtaken(posted, &post(&first)).await,
        (400, "Journal is not a draft".to_owned())
    );

    let archived = "UPDATE accounts SET is_archived = true WHERE code = '5000'";
    assert_eq!(
        overtaken(archived, &post(&second)).await,
        (409, "Account 5000 is archived".to_owned())
    );

    let period = create_books_period(&owner, "2026-05-01", "2026-05-31").await;
    let lock = format!("/api/v1/books-periods/{}/lock", id_of(&period));
    let locked = "UPDATE books_periods SET status = 'locked'";
    assert_eq!(
        overtaken(locked, &lock).await,
        (409, "Books period is already locked".to_owned())
    );
}
