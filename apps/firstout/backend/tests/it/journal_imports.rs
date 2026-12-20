//! B7 SimplePay journal CSV import (#568).

use actix_web::{HttpServer, http::Method};
use serde_json::{Value, json};

use crate::support::{
    Client, Response, TestApp,
    factories::{
        ledger::{account_balances, create_books_period, id_of, list, post_empty},
        values::dec,
    },
    row,
};

const BALANCED: &str = "Date,Narration,Account,Debit,Credit\n\
    2026-09-01,SimplePay salaries,5000,100.00,\n\
    2026-09-01,SimplePay salaries,1100,,100.00\n";

const UNBALANCED: &str = "Date,Narration,Account,Debit,Credit\n\
    2026-09-01,SimplePay salaries,5000,100.00,\n\
    2026-09-01,SimplePay salaries,1100,,50.00\n";

const MULTI_DATE: &str = "Date,Narration,Account,Debit,Credit\n\
    2026-09-01,Sept salaries,5000,100.00,\n\
    2026-09-01,Sept salaries,1100,,100.00\n\
    2026-10-31,Oct salaries,5000,200.00,\n\
    2026-10-31,Oct salaries,1100,,200.00\n";

#[actix_web::test]
async fn urlencoded_form_limits_and_unsupported_media_match_fastapi() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let post = |kind, body: String| {
        owner
            .request(Method::POST, "/api/v1/journal-imports/preview")
            .bytes(kind, body)
            .send()
    };
    let issue =
        json!({"type":"missing", "loc":["body","file"], "msg":"Field required", "input":null});
    for kind in [
        "text/plain",
        "application/octet-stream",
        "application/json",
        "",
    ] {
        let reply = post(kind, "file=ignored".into()).await;
        assert_eq!(reply.expect(422), json!({"detail":[issue]}));
    }
    let urlencoded = "application/x-www-form-urlencoded";
    let reply = post(urlencoded, "file=first&file=last".into()).await;
    assert_eq!(
        reply.expect(422),
        json!({"detail":[{
            "type":"value_error", "loc":["body","file"],
            "msg":"Value error, Expected UploadFile, received: <class 'str'>", "input":"last", "ctx":{"error":{}}
        }]})
    );
    let reply = post(urlencoded, "note=x&".repeat(1000)).await;
    assert_eq!(reply.expect(422), json!({"detail":[issue]}));
    let reply = post(urlencoded, "note=x&".repeat(1001)).await;
    assert_eq!(
        reply.expect(400),
        json!({"detail":"Too many fields. Maximum number of fields is 1000."})
    );
    let reply = post(urlencoded, format!("k={}", "x".repeat(1024 * 1024 - 1))).await;
    assert_eq!(reply.expect(422), json!({"detail":[issue]}));
    let reply = post(urlencoded, format!("k={}", "x".repeat(1024 * 1024))).await;
    assert_eq!(
        reply.expect(400),
        json!({"detail":"Field exceeded maximum size of 1024KB."})
    );
}

#[actix_web::test]
async fn multipart_journal_preview_keeps_the_wire_order_of_mixed_fields() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let path = "/api/v1/journal-imports/preview";
    let csv = |filename, text: &'static str| ("file", filename, "text/csv", text.as_bytes());
    let both = owner
        .request(Method::POST, path)
        .multipart(
            &[("file", "earlier text"), ("other", "ignored")],
            &[csv("first.csv", UNBALANCED), csv("last.csv", BALANCED)],
        )
        .send()
        .await
        .expect(200);
    assert_eq!(both["balanced"], true);
    assert_eq!(both["credit_total"], "100.00");

    for (text, issue) in [
        (
            "",
            json!({"type":"missing", "loc":["body","file"], "msg":"Field required", "input":null}),
        ),
        (
            "last text",
            json!({"type":"value_error", "loc":["body","file"], "msg":"Value error, Expected UploadFile, received: <class 'str'>", "input":"last text", "ctx":{"error":{}}}),
        ),
    ] {
        let body = format!(
            "--fx4\r\nContent-Disposition: form-data; name=\"file\"; filename=\"payroll.csv\"\r\nContent-Type: text/csv\r\n\r\n{BALANCED}\r\n--fx4\r\nContent-Disposition: form-data; name=\"file\"\r\n\r\n{text}\r\n--fx4--\r\n"
        );
        let answer = owner
            .request(Method::POST, path)
            .bytes("multipart/form-data; boundary=fx4", body)
            .send()
            .await;
        assert_eq!(answer.expect(422), json!({"detail":[issue]}));
    }
}

#[actix_web::test]
async fn multipart_journal_preview_distinguishes_empty_form_from_malformed_body() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let path = "/api/v1/journal-imports/preview";
    for body in ["--fx4--\r\n", "--fx4--", ""] {
        let answer = owner
            .request(Method::POST, path)
            .bytes("multipart/form-data; boundary=\"fx4\"", body)
            .send()
            .await;
        assert_eq!(
            answer.expect(422),
            json!({"detail":[{"type":"missing", "loc":["body","file"], "msg":"Field required", "input":null}]})
        );
    }
    let answer = owner
        .request(Method::POST, path)
        .bytes("multipart/form-data; boundary=fx4", "--wrong--\r\n")
        .send()
        .await;
    assert_eq!(
        answer.expect(400),
        json!({"detail":"There was an error parsing the body"})
    );
    let answer = owner
        .request(Method::POST, path)
        .bytes("multipart/form-data", "--fx4--\r\n")
        .send()
        .await;
    assert_eq!(
        answer.expect(400),
        json!({"detail":"Missing boundary in multipart."})
    );
}

#[actix_web::test]
async fn multipart_journal_preview_preserves_parser_limits() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let path = "/api/v1/journal-imports/preview";
    let too_large = "x".repeat(1024 * 1024 + 1);
    let too_many_fields = vec![("note", "synthetic"); 1001];
    let too_many_files = vec![("file", "synthetic.csv", "text/csv", BALANCED.as_bytes()); 1001];
    for (fields, files, detail) in [
        (
            &[("note", too_large.as_str())][..],
            &[][..],
            "Part exceeded maximum size of 1024KB.",
        ),
        (
            too_many_fields.as_slice(),
            &[][..],
            "Too many fields. Maximum number of fields is 1000.",
        ),
        (
            &[][..],
            too_many_files.as_slice(),
            "Too many files. Maximum number of files is 1000.",
        ),
    ] {
        let response = owner
            .request(Method::POST, path)
            .multipart(fields, files)
            .send()
            .await;
        assert_eq!(response.expect(400), json!({"detail":detail}));
    }
}

#[actix_web::test]
async fn local_multipart_round_trip_for_journal() {
    let app = TestApp::new().await;
    let token = app.token_for("owner@example.com").sign();
    let state = app.state().clone();
    let server = HttpServer::new(move || firstout_backend::app::create(state.clone()))
        .workers(1)
        .bind(("127.0.0.1", 0))
        .unwrap();
    let url = format!(
        "http://{}/api/v1/journal-imports/preview",
        server.addrs()[0]
    );
    let running = server.run();
    let stop = running.handle();
    actix_web::rt::spawn(running);
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(8))
        .build()
        .unwrap();
    let post = |body: String| {
        client
            .post(&url)
            .bearer_auth(&token)
            .header("host", "test")
            .header("content-type", "multipart/form-data; boundary=fx4")
            .body(body)
            .send()
    };
    let file = |name, csv| {
        format!(
            "--fx4\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\r\n{csv}\r\n"
        )
    };
    let preview = post(format!(
        "{}{}--fx4--\r\n",
        file("first.csv", UNBALANCED),
        file("final.csv", BALANCED)
    ))
    .await
    .unwrap();
    assert_eq!(preview.status(), 200);
    assert_eq!(preview.json::<Value>().await.unwrap()["balanced"], true);
    let missing = post("--fx4--\r\n".into()).await.unwrap();
    assert_eq!(missing.status(), 422);
    assert_eq!(
        missing.json::<Value>().await.unwrap()["detail"][0]["type"],
        "missing"
    );
    stop.stop(false).await;
}

async fn upload(client: &Client, action: &str, csv: &str) -> Response {
    client
        .request(Method::POST, &format!("/api/v1/journal-imports/{action}"))
        .multipart(
            &[],
            &[("file", "simplepay.csv", "text/csv", csv.as_bytes())],
        )
        .send()
        .await
}

async fn expenses(client: &Client, from: &str, to: &str) -> Value {
    client
        .get(&format!("/api/v1/reports/profit-loss?from={from}&to={to}"))
        .await
        .expect(200)["expenses"]
        .take()
}

#[actix_web::test]
async fn test_commit_balanced_csv_posts_journal_and_moves_pnl() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let imported = upload(&owner, "commit", BALANCED).await.expect(201);
    assert_eq!(list(&imported).len(), 1);
    let body = &imported[0];
    assert!(body["journal_number"].as_str().unwrap().starts_with("JE-"));
    assert_eq!(body["source"], "import:simplepay");
    assert_eq!(body["status"], "posted");
    assert_eq!(body["memo"], "SimplePay salaries");
    assert_eq!(body["entry_date"], "2026-09-01");
    assert_eq!(body["debit_total_zar"], "100.00");
    assert_eq!(body["credit_total_zar"], "100.00");

    let listed = owner.get("/api/v1/journals").await.expect(200);
    row(&listed["items"], "id", id_of(body));

    let balances = account_balances(&owner).await;
    assert_eq!(balances["5000"], "100.00");
    assert_eq!(balances["1100"], "-100.00");

    let expenses = expenses(&owner, "2026-09-01", "2026-09-30").await;
    assert_eq!(row(&expenses, "code", "5000")["amount_zar"], "100.00");
}

#[actix_web::test]
async fn test_commit_unbalanced_csv_returns_400() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let resp = upload(&owner, "commit", UNBALANCED).await;
    assert_eq!(resp.status(), 400);
    let detail = resp.detail().to_lowercase();
    assert!(
        detail.contains("balance") || detail.contains("line"),
        "{detail}"
    );
}

#[actix_web::test]
async fn test_second_commit_same_month_returns_409() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    upload(&owner, "commit", BALANCED).await.expect(201);
    let second = upload(&owner, "commit", BALANCED).await;
    assert_eq!(second.status(), 409);
    assert_eq!(
        second.detail(),
        "SimplePay import already exists for this month"
    );
}

#[actix_web::test]
async fn preview_amounts_keep_the_sign_of_zero_and_round_once() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    // Just above half a cent, further right than a 28 place number reaches.
    let above_half = format!("1.005{}1", "0".repeat(30));
    let csv = format!(
        "Date,Narration,Account,Debit,Credit\n\
         2026-09-01,Pay,5000,{above_half},(0.00)\n\
         2026-09-01,Pay,1100,-0.004,1.01\n"
    );
    let preview = upload(&owner, "preview", &csv).await.expect(200);
    let amounts: Vec<_> = list(&preview["lines"])
        .iter()
        .map(|line| json!([line["debit_zar"], line["credit_zar"]]))
        .collect();
    assert_eq!(
        json!(amounts),
        json!([["1.01", "-0.00"], ["-0.00", "1.01"]]),
        "{preview}"
    );
    assert_eq!(preview["errors"], json!([]));
    assert_eq!(preview["balanced"], true);

    // A total starts at zero, so it never is a negative one.
    let one_row = "Date,Narration,Account,Debit,Credit\n2026-09-01,Pay,5000,5,-0\n";
    let preview = upload(&owner, "preview", one_row).await.expect(200);
    assert_eq!(preview["lines"][0]["credit_zar"], "-0.00");
    assert_eq!(preview["credit_total"], "0.00");
    assert_eq!(preview["journals"][0]["credit_total"], "0.00");
}

#[actix_web::test]
async fn journal_amounts_too_large_for_cents_are_refused() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let file = |amount: &str| {
        format!(
            "Date,Narration,Account,Debit,Credit\n\
             2026-09-01,Pay,5000,{amount},\n2026-09-01,Pay,1100,,{amount}\n"
        )
    };
    // Python can round 28 digits and no more: it answers 500 here, Rust says what is wrong.
    for amount in [format!("1{}", "0".repeat(26)), "9".repeat(40)] {
        for action in ["preview", "commit"] {
            let refused = upload(&owner, action, &file(&amount)).await;
            assert!(refused.status() >= 400, "{action}: {}", refused.text());
        }
    }
    let largest = format!("{}.99", "9".repeat(26));
    let preview = upload(&owner, "preview", &file(&largest)).await.expect(200);
    assert_eq!(preview["debit_total"], largest);
    assert_eq!(preview["balanced"], true);
    let saved = app.value(
        "SELECT to_jsonb(count(*)) AS value FROM journal_entries",
        &[],
    );
    assert_eq!(saved, json!(0));
}

#[actix_web::test]
async fn test_preview_unbalanced_returns_200_with_errors() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let body = upload(&owner, "preview", UNBALANCED).await.expect(200);
    assert_eq!(body["balanced"], json!(false));
    let errors = list(&body["errors"]);
    assert!(!errors.is_empty());
    assert!(errors.iter().any(|error| {
        let message = error["message"].as_str().unwrap().to_lowercase();
        message.contains("balance")
    }));
    assert_eq!(body["debit_total"], "100.00");
    assert_eq!(body["credit_total"], "50.00");
}

#[actix_web::test]
async fn test_several_dates_post_one_journal_per_date() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let preview = upload(&owner, "preview", MULTI_DATE).await.expect(200);
    let journals: Vec<Value> = list(&preview["journals"])
        .iter()
        .map(|j| {
            json!([
                j["entry_date"],
                j["narration"],
                j["line_count"],
                j["debit_total"]
            ])
        })
        .collect();
    assert_eq!(
        journals,
        [
            json!(["2026-09-01", "Sept salaries", 2, "100.00"]),
            json!(["2026-10-31", "Oct salaries", 2, "200.00"]),
        ]
    );

    let imported = upload(&owner, "commit", MULTI_DATE).await.expect(201);
    let posted: Vec<Value> = list(&imported)
        .iter()
        .map(|j| json!([j["entry_date"], j["memo"], j["debit_total_zar"]]))
        .collect();
    assert_eq!(
        posted,
        [
            json!(["2026-09-01", "Sept salaries", "100.00"]),
            json!(["2026-10-31", "Oct salaries", "200.00"]),
        ]
    );
    let october = expenses(&owner, "2026-10-01", "2026-10-31").await;
    assert_eq!(row(&october, "code", "5000")["amount_zar"], "200.00");

    // The October import is now a duplicate too, not only the first row's month.
    let bonus = "Date,Narration,Account,Debit,Credit\n\
        2026-10-25,Oct bonus,5000,5.00,\n\
        2026-10-25,Oct bonus,1100,,5.00\n";
    assert_eq!(upload(&owner, "commit", bonus).await.status(), 409);
}

#[actix_web::test]
async fn test_several_dates_with_one_unbalanced_date_import_nothing() {
    const PROBLEM: &str = "Rows dated 31 Oct 2026 do not balance";
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let csv = MULTI_DATE.replace("1100,,200.00", "1100,,150.00");
    let preview = upload(&owner, "preview", &csv).await.expect(200);
    assert_eq!(preview["balanced"], json!(false));
    let messages: Vec<&Value> = list(&preview["errors"])
        .iter()
        .map(|error| &error["message"])
        .collect();
    assert_eq!(messages, [PROBLEM]);
    let refused = upload(&owner, "commit", &csv).await;
    assert_eq!(refused.status(), 400);
    assert_eq!(refused.detail(), PROBLEM);
    let balances = account_balances(&owner).await;
    let cost = balances.get("5000").map_or("0", String::as_str);
    assert_eq!(dec(cost), dec("0"));
}

#[actix_web::test]
async fn test_several_dates_with_one_locked_date_import_nothing() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let period = create_books_period(&owner, "2026-10-01", "2026-10-31").await;
    let lock = format!("/api/v1/books-periods/{}/lock", id_of(&period));
    post_empty(&owner, &lock).await.expect(200);
    let refused = upload(&owner, "commit", MULTI_DATE).await;
    assert_eq!(refused.status(), 409);
    assert_eq!(
        refused.detail(),
        "Books period is locked for 31 Oct 2026. Nothing was imported."
    );
    let listed = owner.get("/api/v1/journals").await.expect(200);
    assert!(
        list(&listed["items"])
            .iter()
            .all(|item| item["source"] != "import:simplepay")
    );
}
