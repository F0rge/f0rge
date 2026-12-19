//! Pay on statement at the till: the invoice is issued unpaid, on account, with no payment.

use serde_json::{Value, json};

use crate::support::{
    TestApp,
    factories::{
        customers::customer,
        stock::stocked_at_bedfordview,
        till::SALES,
        till_baskets::CASHIER,
        values::{day, text},
    },
    row,
};

fn payment_journals(app: &TestApp) -> Value {
    app.value(
        "SELECT to_jsonb(count(*)) AS value FROM journal_entries
         WHERE document_type = 'payment' AND team_id = $1::uuid",
        &[&app.team_id().to_string()],
    )
}

#[actix_web::test]
async fn test_statement_sale_issues_unpaid_invoice_without_payment() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, bedford) = stocked_at_bedfordview(&app, &owner, "TILL-STMT-1", 1).await;
    let customer_id = customer("Statement Customer")
        .with("payment_terms_days", 14)
        .create_id(&owner)
        .await;
    // Statement sales take any customer: a credit hold does not block them.
    owner
        .patch(
            &format!("/api/v1/customers/{customer_id}"),
            json!({"on_hold": true, "credit_limit": "1.00"}),
        )
        .await
        .expect(200);
    let journals_before = payment_journals(&app);

    let till = app.staff(CASHIER, "till").await;
    let sale = json!({
        "location_id": bedford,
        "lines": [{"sku_id": sku_id, "qty": 1}],
        "tender": "statement",
        "customer_id": customer_id,
    });
    let body = till.post(SALES, sale).await.expect(201);
    assert_eq!(body["tender"], "statement");
    assert_eq!(body["on_account"], true);
    assert_eq!(body.get("payment_id"), Some(&Value::Null));
    assert_eq!(body.get("payment_number"), Some(&Value::Null));
    assert_eq!(body["due_date"], day(14));
    assert_eq!(body["location"]["on_hand"], 0.0);

    let path = format!("/api/v1/invoices/{}", text(&body["invoice_id"]));
    let invoice = owner.get(&path).await.expect(200);
    assert_eq!(invoice["on_account"], true);
    assert_eq!(invoice["payment_status"], "unpaid");
    assert_eq!(invoice["amount_paid"], "0.00");
    assert!(invoice["balance"].is_string());
    assert_eq!(invoice["balance"], invoice["total_inc_vat"]);

    let payments = app.rows(
        "SELECT id FROM payments WHERE invoice_id = $1::uuid",
        &[text(&body["invoice_id"])],
    );
    assert!(payments.is_empty());
    assert_eq!(payment_journals(&app), journals_before);

    // Settled later through the invoice's Record payment.
    let payment = json!({
        "direction": "in",
        "invoice_id": body["invoice_id"],
        "amount": invoice["total_inc_vat"],
        "currency": "ZAR",
        "paid_on": day(0),
    });
    owner.post("/api/v1/payments", payment).await.expect(201);
    let settled = owner.get(&path).await.json();
    assert_eq!(settled["payment_status"], "paid");
    assert_eq!(settled["balance"], "0.00");
    assert_eq!(settled["on_account"], true);
}

#[actix_web::test]
async fn test_statement_sale_takes_due_date_and_rejects_one_before_issue() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, bedford) = stocked_at_bedfordview(&app, &owner, "TILL-STMT-2", 1).await;
    let till = app.staff(CASHIER, "till").await;
    let due_on = |date: &str| {
        json!({
            "location_id": bedford,
            "lines": [{"sku_id": sku_id, "qty": 1}],
            "tender": "statement",
            "due_date": date,
        })
    };

    let early = till.post(SALES, due_on(&day(-1))).await.expect(400);
    assert_eq!(early["detail"], "Due date cannot be before the issue date");

    let due = day(45);
    let sale = till.post(SALES, due_on(&due)).await.expect(201);
    assert_eq!(sale["due_date"], due);
    let listed = owner.get("/api/v1/invoices").await.expect(200);
    let invoice = row(&listed["items"], "id", text(&sale["invoice_id"]));
    assert_eq!(invoice["on_account"], true);
    assert_eq!(invoice["due_date"], due);
}
