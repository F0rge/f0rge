//! Bill due dates, approval before posting and paying, attachments, archiving and KPIs.

use actix_web::http::Method;
use serde_json::{Value, json};

use crate::support::{
    Client, Response, TestApp,
    factories::{
        parties::create_zar_supplier,
        purchasing::MINIMAL_PDF,
        values::{day, text},
    },
    row,
};

const PNG: &[u8] =
    b"\x89PNG\r\n\x1a\n\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0";
const WORKSPACE: &str = "/api/v1/record-workspaces/bills/query";

/// Posts a rand bill of 100.00 issued today, with other fields of the request on top.
async fn bill(client: &Client, supplier_id: &str, reference: &str, more: Value) -> Response {
    let mut body = json!({
        "supplier_id": supplier_id,
        "supplier_ref": reference,
        "issue_date": day(0),
        "currency": "ZAR",
        "lines": [{"description": "Fabric", "qty": 2, "unit_amount": "50.00"}],
    });
    body.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    client.post("/api/v1/bills", body).await
}

fn path_of(bill: &Value) -> String {
    format!("/api/v1/bills/{}", text(&bill["id"]))
}

/// A post without a body, such as `/bills/{id}/approve`.
async fn act(client: &Client, bill: &Value, action: &str) -> Response {
    let path = format!("{}/{action}", path_of(bill));
    client.post(&path, Value::Null).await
}

async fn ap_balance(client: &Client) -> String {
    let accounts = client.get("/api/v1/accounts").await.expect(200);
    text(&row(&accounts, "code", "2100")["balance_zar"]).to_owned()
}

async fn pay(client: &Client, bill: &Value) -> Response {
    let payment = json!({
        "direction": "out",
        "bill_id": bill["id"],
        "amount": "10.00",
        "currency": "ZAR",
        "paid_on": day(0),
    });
    client.post("/api/v1/payments", payment).await
}

async fn open_bill_ids(client: &Client) -> Vec<Value> {
    let open = client
        .get("/api/v1/payments/open-documents?direction=out")
        .await
        .expect(200);
    let open = open.as_array().unwrap().iter();
    open.map(|item| item["document_id"].clone()).collect()
}

async fn attach(
    client: &Client,
    bill: &Value,
    (filename, content, declared): (&str, &[u8], &str),
) -> Response {
    let request = client
        .request(Method::POST, &format!("{}/attachments", path_of(bill)))
        .multipart(&[], &[("file", filename, declared, content)]);
    request.send().await
}

fn attachment_path(bill: &Value, attachment: &Value) -> String {
    format!("{}/attachments/{}", path_of(bill), text(&attachment["id"]))
}

fn ids(page: &Value) -> Vec<&Value> {
    let items = page["items"].as_array().unwrap().iter();
    items.map(|item| &item["id"]).collect()
}

#[actix_web::test]
async fn test_draft_posts_nothing_until_approved_and_cannot_be_paid() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_zar_supplier(&owner, "Draft Supplier").await;
    let before = ap_balance(&owner).await;
    let draft = json!({"approval_status": "draft"});
    let draft = bill(&owner, &supplier, "DRAFT-1", draft).await.expect(201);
    assert_eq!(draft["approval_status"], "draft");
    assert_eq!(draft["status"], "draft");
    assert_eq!(draft["due_date"], day(30));
    assert_eq!(ap_balance(&owner).await, before);

    let refused = pay(&owner, &draft).await;
    assert_eq!(refused.status(), 400);
    assert!(refused.detail().contains("Approve this bill"));
    assert!(!open_bill_ids(&owner).await.contains(&draft["id"]));

    let submitted = act(&owner, &draft, "submit").await.expect(200);
    assert_eq!(submitted["status"], "awaiting_approval");
    assert_eq!(pay(&owner, &draft).await.status(), 400);

    let approved = act(&owner, &draft, "approve").await.expect(200);
    assert_eq!(approved["approval_status"], "approved");
    assert_eq!(approved["status"], "unpaid");
    assert_ne!(ap_balance(&owner).await, before);
    assert_eq!(act(&owner, &draft, "approve").await.status(), 400);

    assert!(open_bill_ids(&owner).await.contains(&draft["id"]));
    assert_eq!(pay(&owner, &draft).await.status(), 201);
    let events = owner.request(Method::GET, "/api/v1/books-events").query(&[
        ("document_type", "bill"),
        ("document_id", text(&draft["id"])),
    ]);
    let events = events.send().await.expect(200);
    let events = events.as_array().unwrap().iter();
    let mut actions: Vec<&str> = events.map(|event| text(&event["action"])).collect();
    actions.sort_unstable();
    assert_eq!(actions, ["created", "posted"]);
}

#[actix_web::test]
async fn test_saved_and_approved_bill_posts_on_create_with_its_due_date() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_zar_supplier(&owner, "Approved Supplier").await;
    let before = ap_balance(&owner).await;
    let more = json!({"due_date": day(10), "notes": " Net 10 "});
    let body = bill(&owner, &supplier, "APPROVED-1", more)
        .await
        .expect(201);
    assert_eq!(body["approval_status"], "approved");
    assert_eq!(body["due_date"], day(10));
    assert_eq!(body["notes"], "Net 10");
    assert_ne!(ap_balance(&owner).await, before);

    let more = json!({"due_date": day(-1)});
    let early = bill(&owner, &supplier, "APPROVED-2", more).await;
    assert_eq!(early.status(), 422);

    let overdue = owner
        .patch(&path_of(&body), json!({"due_date": day(0), "notes": ""}))
        .await
        .expect(200);
    assert_eq!(overdue.get("notes"), Some(&Value::Null));
    assert_eq!(overdue["due_date"], day(0));
    let cleared = owner
        .patch(&path_of(&body), json!({"due_date": null}))
        .await;
    assert_eq!(cleared.status(), 400);
}

#[actix_web::test]
async fn test_attachments_upload_list_download_and_remove() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_zar_supplier(&owner, "Attachment Supplier").await;
    let bill = bill(&owner, &supplier, "ATT-1", json!({}))
        .await
        .expect(201);

    let pdf = ("invoice.pdf", MINIMAL_PDF, "application/pdf");
    assert_eq!(attach(&owner, &bill, pdf).await.status(), 200);
    let png = ("delivery note.png", PNG, "image/png");
    let second = attach(&owner, &bill, png).await.expect(200);
    let attachments = second["attachments"].as_array().unwrap();
    let listed: Vec<(&str, &str)> = attachments
        .iter()
        .map(|item| (text(&item["filename"]), text(&item["content_type"])))
        .collect();
    assert_eq!(
        listed,
        [
            ("invoice.pdf", "application/pdf"),
            ("delivery note.png", "image/png"),
        ]
    );
    assert_eq!(second["attachment_count"], 2);

    let image = owner.get(&attachment_path(&bill, &attachments[1])).await;
    assert_eq!(image.status(), 200);
    assert_eq!(image.header("content-type"), Some("image/png"));
    assert_eq!(image.bytes(), PNG);

    let rejected = attach(&owner, &bill, ("notes.txt", b"plain text", "text/plain")).await;
    assert_eq!(rejected.status(), 400);

    let first = attachment_path(&bill, &attachments[0]);
    let removed = owner.delete(&first).await.expect(200);
    let left = removed["attachments"].as_array().unwrap().iter();
    let left: Vec<&Value> = left.map(|item| &item["filename"]).collect();
    assert_eq!(left, ["delivery note.png"]);
    assert_eq!(owner.get(&first).await.status(), 404);
}

/// The Python test also checks `_content_disposition` itself with control characters and
/// quotes in the name: a unit test beside the function that replaces it.
#[actix_web::test]
async fn test_attachment_names_outside_latin_1_download() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_zar_supplier(&owner, "Unicode Supplier").await;
    let bill = bill(&owner, &supplier, "UNI-1", json!({}))
        .await
        .expect(201);
    let pdf = ("Invoice – März.pdf", MINIMAL_PDF, "application/pdf");
    let uploaded = attach(&owner, &bill, pdf).await.expect(200);

    let path = attachment_path(&bill, &uploaded["attachments"][0]);
    let resp = owner.get(&path).await;
    assert_eq!(resp.status(), 200);
    assert_eq!(
        resp.header("content-disposition"),
        Some(
            "attachment; filename=\"Invoice _ M_rz.pdf\"; \
             filename*=UTF-8''Invoice%20%E2%80%93%20M%C3%A4rz.pdf"
        )
    );
}

#[actix_web::test]
async fn test_attachment_type_comes_from_the_file_bytes() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_zar_supplier(&owner, "Magic Supplier").await;
    let bill = bill(&owner, &supplier, "MAGIC-1", json!({}))
        .await
        .expect(201);
    let gif = [b"GIF89a".as_slice(), &[0; 16]].concat();
    let wrong: [(&str, &[u8], &str); 3] = [
        ("invoice.pdf", b"<html>not a pdf</html>", "application/pdf"),
        ("photo.png", &gif, "image/png"),
        ("photo.jpg", b"plain text", "image/jpeg"),
    ];
    for file in wrong {
        let resp = attach(&owner, &bill, file).await;
        assert_eq!(resp.status(), 400, "{}", file.0);
    }

    let renamed = attach(&owner, &bill, ("scan.pdf", PNG, "application/pdf"))
        .await
        .expect(200);
    assert_eq!(renamed["attachments"][0]["content_type"], "image/png");
}

#[actix_web::test]
async fn test_previous_release_file_shows_as_read_only_attachment() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_zar_supplier(&owner, "Legacy Supplier").await;
    let bill = bill(&owner, &supplier, "LEGACY-1", json!({}))
        .await
        .expect(201);
    let pdf = ("invoice.pdf", MINIMAL_PDF, "application/pdf");
    let uploaded = attach(&owner, &bill, pdf).await.expect(200);
    // The previous release stored its one file on the bill, with no attachment row.
    let id = text(&uploaded["attachments"][0]["id"]);
    let moved = app.sql(
        "UPDATE bills SET pdf_storage_key = a.storage_key
         FROM bill_attachments a WHERE a.bill_id = bills.id AND a.id = $1::uuid",
        &[id],
    );
    assert_eq!(moved, 1);
    app.sql("DELETE FROM bill_attachments WHERE id = $1::uuid", &[id]);

    let detail = owner.get(&path_of(&bill)).await.expect(200);
    assert_eq!(detail["attachment_count"], 1);
    let [legacy] = detail["attachments"].as_array().unwrap().as_slice() else {
        panic!("{detail}")
    };
    assert_eq!(legacy["read_only"], true);
    assert_eq!(
        legacy["filename"],
        format!("{}.pdf", text(&bill["bill_number"]))
    );
    assert_eq!(legacy["content_type"], "application/pdf");

    let path = attachment_path(&bill, legacy);
    let download = owner.get(&path).await;
    assert_eq!(download.status(), 200);
    assert_eq!(download.bytes(), MINIMAL_PDF);
    assert_eq!(owner.delete(&path).await.status(), 404);

    // New uploads list after it and stay removable.
    let other = ("other.pdf", MINIMAL_PDF, "application/pdf");
    let added = attach(&owner, &bill, other).await.expect(200);
    let read_only = added["attachments"].as_array().unwrap().iter();
    let read_only: Vec<&Value> = read_only.map(|item| &item["read_only"]).collect();
    assert_eq!(read_only, [true, false]);
}

#[actix_web::test]
async fn test_archive_hides_bill_from_workspace_payments_and_kpis() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = create_zar_supplier(&owner, "Archive Supplier").await;
    let issued_early = json!({"issue_date": day(-40)});
    let overdue = bill(&owner, &supplier, "KPI-OVERDUE", issued_early)
        .await
        .expect(201);
    let soon = bill(&owner, &supplier, "KPI-SOON", json!({"due_date": day(3)}))
        .await
        .expect(201);
    for (reference, status) in [("KPI-WAIT", "awaiting_approval"), ("KPI-DRAFT", "draft")] {
        let more = json!({"approval_status": status});
        bill(&owner, &supplier, reference, more).await;
    }
    assert_eq!(overdue["status"], "overdue");

    let summary = owner.get("/api/v1/bills/summary").await.expect(200);
    assert_eq!(summary["overdue_count"], 1);
    assert_eq!(summary["overdue_zar"], "100.00");
    assert_eq!(summary["due_soon_count"], 1);
    assert_eq!(summary["due_soon_zar"], "100.00");
    assert_eq!(summary["awaiting_approval_count"], 1);
    assert_eq!(summary["draft_count"], 1);
    // Approved and awaiting approval are owed; drafts are not yet.
    assert_eq!(summary["owing_count"], 3);
    assert_eq!(summary["owing_zar"], "300.00");

    let filter = json!({"field": "status", "operator": "eq", "value": "overdue"});
    let query = owner
        .post(WORKSPACE, json!({"filters": [filter]}))
        .await
        .expect(200);
    assert_eq!(ids(&query), [&overdue["id"]]);

    // An approved bill that still owes is voided, not archived (BL2); a void bill is archived.
    assert_eq!(act(&owner, &overdue, "archive").await.status(), 400);
    let archived = act(&owner, &overdue, "void").await.expect(200);
    assert_eq!(archived["is_archived"], true);
    assert_eq!(act(&owner, &overdue, "archive").await.status(), 400);
    assert!(!open_bill_ids(&owner).await.contains(&overdue["id"]));
    assert_eq!(pay(&owner, &overdue).await.status(), 400);
    assert_eq!(act(&owner, &overdue, "approve").await.status(), 400);
    let summary = owner.get("/api/v1/bills/summary").await.expect(200);
    assert_eq!(summary["overdue_count"], 0);

    let lifecycle = owner
        .post(WORKSPACE, json!({"lifecycle": "archived"}))
        .await
        .expect(200);
    assert_eq!(ids(&lifecycle), [&overdue["id"]]);
    assert_eq!(lifecycle["counts"], json!({"active": 3, "archived": 1}));

    assert_eq!(act(&owner, &overdue, "restore").await.status(), 400);
    let draft = json!({"approval_status": "draft"});
    let gone = bill(&owner, &supplier, "KPI-GONE", draft).await.expect(201);
    assert_eq!(act(&owner, &gone, "archive").await.status(), 200);
    let restored = act(&owner, &gone, "restore").await.expect(200);
    assert_eq!(restored["is_archived"], false);
    assert!(open_bill_ids(&owner).await.contains(&soon["id"]));
}
