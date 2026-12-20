//! Archives retain history and prevent new business until the account is restored.

use actix_web::http::Method;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, TestApp,
    factories::{
        invoices::free_line,
        parties::{archive_party, create_party},
        portal::{invitation_token, personal_client, verified_person},
        skus::priced_sku,
        storefront,
        values::{day, text},
    },
};

/// A party called `Archive <kind>`, with these other fields.
async fn party(client: &Client, kind: &str, fields: Value) -> Value {
    let mut body = json!({"name": format!("Archive {kind} ")});
    body.as_object_mut()
        .unwrap()
        .extend(fields.as_object().unwrap().clone());
    create_party(client, kind, body).await
}

async fn counts(client: &Client, kind: &str) -> Value {
    let path = format!("/api/v1/{kind}/archive-counts");
    client.get(&path).await.expect(200)
}

async fn listed(client: &Client, kind: &str, archived: bool) -> Vec<Value> {
    let filter = if archived { "?archived=true" } else { "" };
    let path = format!("/api/v1/{kind}{filter}");
    let rows = client.get(&path).await.expect(200);
    let rows = rows.as_array().unwrap().iter();
    rows.map(|row| row["id"].clone()).collect()
}

#[actix_web::test]
async fn test_archive_restore_lists_counts_and_preserves_detail() {
    for kind in ["customers", "suppliers"] {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let party = party(&owner, kind, json!({})).await;
        let id = text(&party["id"]);
        assert_eq!(party["is_archived"], false);
        let before = counts(&owner, kind).await;
        let archived = archive_party(&owner, kind, id, true).await.expect(200);
        assert_eq!(archived["is_archived"], true);
        // Repeating the desired state must not move counts twice.
        let again = archive_party(&owner, kind, id, true).await;
        assert_eq!(again.status(), 200);
        assert!(!listed(&owner, kind, false).await.contains(&party["id"]));
        assert!(listed(&owner, kind, true).await.contains(&party["id"]));
        let detail = owner.get(&format!("/api/v1/{kind}/{id}")).await.expect(200);
        assert_eq!(detail["name"], party["name"]);
        let moved = json!({
            "active": before["active"].as_i64().unwrap() - 1,
            "archived": before["archived"].as_i64().unwrap() + 1,
        });
        assert_eq!(counts(&owner, kind).await, moved, "{kind}");
        let restored = archive_party(&owner, kind, id, false).await.expect(200);
        assert_eq!(restored["is_archived"], false);
        assert_eq!(counts(&owner, kind).await, before, "{kind}");
        assert!(listed(&owner, kind, false).await.contains(&party["id"]));
    }
}

#[actix_web::test]
async fn test_foreign_tenant_party_not_found_or_counted() {
    for (kind, insert, stored) in [
        (
            "customers",
            "INSERT INTO customers (id, team_id, name, is_archived, created_at, updated_at)
             VALUES ($1::uuid, $2::uuid, 'Archive foreign party', true, now(), now())",
            "SELECT to_jsonb(is_archived) AS value FROM customers WHERE id = $1::uuid",
        ),
        (
            "suppliers",
            "INSERT INTO suppliers (id, team_id, name, is_archived, created_at, updated_at)
             VALUES ($1::uuid, $2::uuid, 'Archive foreign party', true, now(), now())",
            "SELECT to_jsonb(is_archived) AS value FROM suppliers WHERE id = $1::uuid",
        ),
    ] {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let before = counts(&owner, kind).await;
        let other = app.add_team("archive-other-org").to_string();
        let foreign = Uuid::new_v4().to_string();
        app.sql(insert, &[&foreign, &other]);
        let detail = owner.get(&format!("/api/v1/{kind}/{foreign}")).await;
        assert_eq!(detail.status(), 404, "{kind}");
        let restore = archive_party(&owner, kind, &foreign, false).await;
        assert_eq!(restore.status(), 404, "{kind}");
        assert_eq!(counts(&owner, kind).await, before, "{kind}");
        assert!(!listed(&owner, kind, true).await.contains(&json!(foreign)));
        assert_eq!(app.value(stored, &[&foreign]), true, "{kind}");
    }
}

fn invoice_body(customer_id: &str) -> Value {
    json!({
        "customer_id": customer_id,
        "issue_date": day(0),
        "lines": [free_line("Archive history", 1, "100")],
    })
}

/// An `invoice_body` as a monthly schedule that starts today.
fn schedule_body(customer_id: &str) -> Value {
    let mut body = invoice_body(customer_id);
    body["day_of_month"] = json!(1);
    body["next_date"] = json!(day(0));
    body
}

#[actix_web::test]
async fn test_new_customer_documents_reject_archive() {
    for document in [
        "invoices",
        "quotes",
        "laybys",
        "repeating-invoices",
        "till/sales",
    ] {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let party = party(&owner, "customers", json!({})).await;
        let id = text(&party["id"]);
        archive_party(&owner, "customers", id, true).await;
        let line = json!({"sku_id": Uuid::new_v4(), "qty": 1});
        let mut body = match document {
            "invoices" => invoice_body(id),
            "repeating-invoices" => schedule_body(id),
            _ => json!({"customer_id": id, "lines": [line]}),
        };
        if matches!(document, "laybys" | "till/sales") {
            let locations = owner.get("/api/v1/locations").await.expect(200);
            let showroom = locations
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["type"] == "showroom")
                .unwrap();
            body["location_id"] = showroom["id"].clone();
            body["tender"] = json!("cash");
        }
        if document == "laybys" {
            body["due_date"] = json!(day(0));
            body["hold_stock"] = json!(false);
            body["deposit_amount"] = json!("1");
        }
        let response = owner.post(&format!("/api/v1/{document}"), body).await;
        assert_eq!(response.status(), 400, "{document}: {}", response.text());
        assert!(
            response.text().contains("Restore this customer"),
            "{document}"
        );
    }
}

/// A staff sales order originates from a quote, so Python calls the draft service directly.
#[actix_web::test]
async fn test_new_customer_documents_reject_archive_sales_orders() {
    use firstout_backend::{
        application::sales_orders,
        domain::{error::Kind, sales_orders::OrderLineInput},
    };

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = party(&owner, "customers", json!({})).await;
    let id = text(&customer["id"]);
    archive_party(&owner, "customers", id, true)
        .await
        .expect(200);
    let id = id.parse().unwrap();
    let line = OrderLineInput {
        sku_id: Uuid::new_v4(),
        qty: 1,
        notes: None,
    };
    let error = app
        .state()
        .tx(Some(app.team_id()), |tx| {
            sales_orders::create_draft(tx, id, &[line], None, None)
        })
        .unwrap_err();
    assert!(error.is(Kind::Validation));
    assert!(error.to_string().contains("Restore this customer"));
}

#[actix_web::test]
async fn test_new_supplier_documents_reject_archive() {
    for document in ["purchase-orders", "bills", "proformas"] {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let party = party(&owner, "suppliers", json!({})).await;
        let id = text(&party["id"]);
        archive_party(&owner, "suppliers", id, true).await;
        let today = day(0);
        let path = format!("/api/v1/{document}");
        let request = owner.request(Method::POST, &path);
        let request = match document {
            "proformas" => request.multipart(
                &[
                    ("supplier_id", id),
                    ("invoice_number", "archive"),
                    ("invoice_date", &today),
                ],
                &[(
                    "file",
                    "archive.pdf",
                    "application/pdf",
                    b"%PDF-1.4 synthetic",
                )],
            ),
            "bills" => request.json(json!({
                "supplier_id": id,
                "supplier_ref": "archive",
                "issue_date": today,
                "currency": "ZAR",
                "lines": [{"description": "Archive", "qty": 1, "unit_amount": "100"}],
            })),
            _ => request.json(json!({
                "supplier_id": id,
                "lines": [{"description": "Archive", "qty": 1, "factory_unit_amount": "100"}],
            })),
        };
        let response = request.send().await;
        assert_eq!(response.status(), 400, "{document}: {}", response.text());
        assert!(
            response.text().contains("Restore this supplier"),
            "{document}"
        );
    }
}

#[actix_web::test]
async fn test_archived_history_keeps_balances_and_accepts_payment() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let party = party(&owner, "customers", json!({})).await;
    let id = text(&party["id"]);
    let invoice = owner
        .post("/api/v1/invoices", invoice_body(id))
        .await
        .expect(201);
    archive_party(&owner, "customers", id, true).await;
    let path = format!("/api/v1/invoices/{}", text(&invoice["id"]));
    let historical = owner.get(&path).await.expect(200);
    assert_eq!(historical["customer_name"], party["name"]);
    let customer_path = format!("/api/v1/customers/{id}");
    let detail = owner.get(&customer_path).await.expect(200);
    assert_eq!(detail["open_invoices_count"], 1);
    let payment = json!({
        "direction": "in",
        "invoice_id": invoice["id"],
        "amount": "115",
        "currency": "ZAR",
        "paid_on": day(0),
    });
    owner.post("/api/v1/payments", payment).await.expect(201);
    let detail = owner.get(&customer_path).await.expect(200);
    assert_eq!(detail["open_invoices_count"], 0);
    archive_party(&owner, "customers", id, false).await;
    let next = owner.post("/api/v1/invoices", invoice_body(id)).await;
    assert_eq!(next.status(), 201);
}

#[actix_web::test]
async fn test_archive_stops_repeating_occurrence_without_advancing_date() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let party = party(&owner, "customers", json!({})).await;
    let id = text(&party["id"]);
    let body = schedule_body(id);
    let next_date = body["next_date"].clone();
    let schedule = owner
        .post("/api/v1/repeating-invoices", body)
        .await
        .expect(201);
    archive_party(&owner, "customers", id, true).await;
    let path = format!("/api/v1/repeating-invoices/{}", text(&schedule["id"]));
    let blocked = owner.post(&format!("{path}/run"), Value::Null).await;
    assert_eq!(blocked.status(), 400);
    assert!(blocked.text().contains("Restore this customer"));
    let persisted = owner.get(&path).await.expect(200);
    assert_eq!(persisted["next_date"], next_date);
}

#[actix_web::test]
async fn test_archive_blocks_new_portal_invites_but_existing_access_stays_manageable() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let party = party(&owner, "customers", json!({"customer_type": "trade"})).await;
    let id = text(&party["id"]);
    archive_party(&owner, "customers", id, true).await;
    let path = format!("/api/v1/customers/{id}/portal-invitations");
    let blocked = owner
        .post(&path, json!({"email": "archive-portal@example.com"}))
        .await;
    assert_eq!(blocked.status(), 400);
    assert!(blocked.text().contains("Restore this customer"));
    assert_eq!(owner.get(&path).await.status(), 200);
}

#[actix_web::test]
async fn test_existing_quote_can_be_accepted_after_archiving_customer() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let party = party(&owner, "customers", json!({})).await;
    let sku = priced_sku(&owner, "ARCHIVE-QUOTE", "1000.00").await;
    let lines = json!([{"sku_id": sku["id"], "qty": 1}]);
    let quote = owner
        .post(
            "/api/v1/quotes",
            json!({"customer_id": party["id"], "lines": lines}),
        )
        .await
        .expect(201);
    archive_party(&owner, "customers", text(&party["id"]), true).await;
    let path = format!("/api/v1/quotes/{}", text(&quote["id"]));
    let accepted = owner
        .post(&format!("{path}/accept"), json!({"hold_stock": false}))
        .await
        .expect(200);
    assert_eq!(accepted["customer_id"], party["id"]);
    assert_eq!(owner.get(&format!("{path}/pdf")).await.status(), 200);
}

#[actix_web::test]
async fn test_paid_storefront_handoff_retains_archived_customer() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (order, _sku_id) = storefront::paid_order(&app, &owner, "archive").await;
    let email = json!({"email": order["customer"]["email"]});
    let party = party(&owner, "customers", email).await;
    let id = text(&party["id"]);
    archive_party(&owner, "customers", id, true).await;
    let shop = storefront::shop(&app, false).await;
    let imported = shop
        .post("/api/v1/ops-commerce/v1/orders", order)
        .await
        .expect(201);
    let customer = app.value(
        "SELECT to_jsonb(customer_id) AS value FROM sales_orders WHERE id = $1::uuid",
        &[text(&imported["sales_order_id"])],
    );
    assert_eq!(customer, party["id"]);
    let detail = owner
        .get(&format!("/api/v1/customers/{id}"))
        .await
        .expect(200);
    assert_eq!(detail["is_archived"], true);
}

#[actix_web::test]
async fn test_archived_portal_account_cannot_enroll_or_create_orders() {
    for before_accept in [true, false] {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        verified_person(&app, "user_customer", "customer@example.com");
        let body = json!({"name": "Approved trade customer", "customer_type": "trade"});
        let customer = create_party(&owner, "customers", body).await;
        let customer_id = text(&customer["id"]);
        let invitation = owner
            .post(
                &format!("/api/v1/customers/{customer_id}/portal-invitations"),
                json!({"email": "customer@example.com"}),
            )
            .await
            .expect(201);
        if before_accept {
            archive_party(&owner, "customers", customer_id, true).await;
        }
        let person = personal_client(&app, "user_customer");
        let accepted = person
            .post(
                "/api/v1/portal/invitations/accept",
                json!({"token": invitation_token(&invitation)}),
            )
            .await;
        if before_accept {
            assert_eq!(accepted.status(), 400);
            assert!(accepted.text().contains("Restore this customer"));
            continue;
        }
        let access = accepted.expect(201);
        archive_party(&owner, "customers", customer_id, true).await;
        let buyer = person.with_header("X-Firstout-Portal-Access", text(&access["id"]));
        let lines = json!([{"sku_id": Uuid::new_v4(), "qty": 1}]);
        let placed = buyer
            .post("/api/v1/portal/orders", json!({"lines": lines}))
            .await;
        assert_eq!(placed.status(), 400);
        assert!(placed.text().contains("Restore this customer"));
        assert_eq!(buyer.get("/api/v1/portal/orders").await.status(), 200);
    }
}

#[actix_web::test]
async fn test_archived_supplier_cannot_be_new_catalogue_assignment_until_restored() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = party(&owner, "suppliers", json!({})).await;
    let id = text(&supplier["id"]);
    let sku = priced_sku(&owner, "ARCHIVE-SUPPLIER-ASSIGN", "1000.00").await;
    let path = format!("/api/v1/skus/{}", text(&sku["id"]));
    let assign = json!({"preferred_supplier_id": id});
    archive_party(&owner, "suppliers", id, true).await;
    let blocked = owner.patch(&path, assign.clone()).await;
    assert_eq!(blocked.status(), 400);
    assert!(blocked.text().contains("Restore this supplier"));
    let item = owner.get(&path).await.expect(200);
    assert_eq!(item.get("preferred_supplier_id"), Some(&Value::Null));
    archive_party(&owner, "suppliers", id, false).await;
    assert_eq!(owner.patch(&path, assign).await.status(), 200);
    archive_party(&owner, "suppliers", id, true).await;
    // Existing references can remain in a later edit without becoming new assignments.
    let edit = json!({"preferred_supplier_id": id, "lead_time_days": 21});
    assert_eq!(owner.patch(&path, edit).await.status(), 200);
}
