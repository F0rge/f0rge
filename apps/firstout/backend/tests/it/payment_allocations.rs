//! Receipts and supplier payments shared over several documents, and money on account.

use rust_decimal::Decimal;
use serde_json::{Value, json};

use crate::support::{
    Client, TestApp,
    factories::{
        customers::create_customer,
        invoices::create_invoice,
        ledger::{account_balances, account_ids, id_of, list, post_empty},
        values::{dec, decimal},
    },
    row,
};

const PAYMENTS: &str = "/api/v1/payments";

/// An invoice of R115.00. Returns its ID.
async fn invoice(client: &Client, customer_id: &str) -> String {
    let invoice = create_invoice(client, customer_id, "2026-09-01", "100.00", "Desk").await;
    id_of(&invoice).to_owned()
}

/// Each invoice owes this much, and both the aged report and account 1200 show the total.
async fn assert_receivables(client: &Client, expected: &[(&str, &str)]) {
    let invoices = client.get("/api/v1/invoices").await.expect(200);
    for (invoice_id, balance) in expected {
        let invoice = row(&invoices["items"], "id", invoice_id);
        assert_eq!(decimal(&invoice["balance"]), dec(balance));
    }
    let total: Decimal = expected.iter().map(|(_, balance)| dec(balance)).sum();
    let aged = client
        .get("/api/v1/reports/aged-ar?as_of=2026-09-15")
        .await
        .expect(200);
    assert_eq!(decimal(&aged["total_zar"]), total);
    assert_balances(client, &[("1200", &total.to_string())]).await;
}

async fn assert_balances(client: &Client, expected: &[(&str, &str)]) {
    let balances = account_balances(client).await;
    for (code, amount) in expected {
        assert_eq!(dec(&balances[*code]), dec(amount), "{code}");
    }
}

#[actix_web::test]
async fn test_receipt_allocates_three_invoices_and_can_apply_and_reverse_money_on_account() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = create_customer(&owner, "Allocation Customer").await;
    let first = invoice(&owner, &customer).await;
    let second = invoice(&owner, &customer).await;
    let third = invoice(&owner, &customer).await;
    let payload = json!({
        "direction": "in",
        "party_id": customer,
        "amount": "300.00",
        "currency": "ZAR",
        "paid_on": "2026-09-02",
        "allocations": [
            {"document_id": first, "amount": "115.00"},
            {"document_id": second, "amount": "115.00"},
            {"document_id": third, "amount": "30.00"},
        ],
    });
    let receipt = owner.post(PAYMENTS, payload).await.expect(201);
    assert_eq!(list(&receipt["allocations"]).len(), 3);
    assert_eq!(decimal(&receipt["amount_on_account"]), dec("40"));
    let path = format!("{PAYMENTS}/{}", id_of(&receipt));
    let listed = owner
        .get(&format!("{PAYMENTS}?customer_id={customer}"))
        .await
        .expect(200);
    let listed: Vec<&str> = list(&listed["items"]).iter().map(id_of).collect();
    assert_eq!(listed, [id_of(&receipt)]);
    let linked = owner
        .get(&format!("{PAYMENTS}?invoice_id={third}"))
        .await
        .expect(200);
    assert_eq!(linked["items"][0]["id"], receipt["id"]);
    let part_paid = [(&*first, "0"), (&*second, "0"), (&*third, "85")];
    assert_receivables(&owner, &part_paid).await;
    assert_balances(&owner, &[("1100", "300"), ("2300", "-40")]).await;
    let journals = owner.get("/api/v1/journals").await.expect(200);
    let journal = row(&journals["items"], "document_id", id_of(&receipt));
    let journal = owner
        .get(&format!("/api/v1/journals/{}", id_of(journal)))
        .await
        .expect(200);
    let bank_lines: Vec<&Value> = list(&journal["lines"])
        .iter()
        .filter(|line| line["account_code"] == "1100")
        .collect();
    assert_eq!(bank_lines.len(), 1);
    assert_eq!(decimal(&bank_lines[0]["debit_zar"]), dec("300"));

    let applied = owner
        .post(
            &format!("{path}/apply-on-account"),
            json!({"invoice_id": third, "amount": "40.00", "applied_on": "2026-09-03"}),
        )
        .await
        .expect(200);
    assert_eq!(decimal(&applied["amount_on_account"]), Decimal::ZERO);
    let application = list(&applied["allocations"])
        .iter()
        .find(|allocation| allocation["applied_on"].is_string())
        .unwrap();
    assert_receivables(&owner, &[(&first, "0"), (&second, "0"), (&third, "45")]).await;
    assert_balances(&owner, &[("1100", "300"), ("2300", "0")]).await;

    let void = format!("{path}/void");
    let reason = json!({"reason": "Entered twice"});
    let refused = owner.post(&void, reason.clone()).await;
    assert_eq!(refused.status(), 400);
    let detail = refused.detail();
    assert!(
        detail.contains("Undo the money on account applications"),
        "{detail}"
    );
    let reverse = format!("{path}/allocations/{}/reverse", id_of(application));
    let undone = post_empty(&owner, &reverse).await.expect(200);
    assert_eq!(decimal(&undone["amount_on_account"]), dec("40"));
    assert_receivables(&owner, &part_paid).await;

    let voided = owner.post(&void, reason).await.expect(200);
    assert_eq!(voided["is_voided"], true);
    assert_eq!(decimal(&voided["amount_on_account"]), Decimal::ZERO);
    assert_receivables(
        &owner,
        &[(&first, "115"), (&second, "115"), (&third, "115")],
    )
    .await;
    assert_balances(&owner, &[("1100", "0"), ("2300", "0")]).await;
}

#[actix_web::test]
async fn test_payment_rejects_overallocation_and_cross_customer_application() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = create_customer(&owner, "Allocation Customer").await;
    let invoice_id = invoice(&owner, &customer).await;
    let another = create_customer(&owner, "Another Customer").await;
    let other_invoice = invoice(&owner, &another).await;
    let payload = |amount: &str, allocations: Value| {
        json!({
            "direction": "in",
            "party_id": customer,
            "currency": "ZAR",
            "paid_on": "2026-09-02",
            "amount": amount,
            "allocations": allocations,
        })
    };
    for (total, portion, detail) in [
        ("99.00", "100.00", "Allocations exceed the payment amount."),
        ("200.00", "116.00", "115.00"),
    ] {
        let body = payload(
            total,
            json!([{"document_id": invoice_id, "amount": portion}]),
        );
        let rejected = owner.post(PAYMENTS, body).await;
        assert_eq!(rejected.status(), 400, "{}", rejected.text());
        assert!(rejected.detail().contains(detail), "{}", rejected.detail());
    }

    let deposit = owner
        .post(PAYMENTS, payload("20.00", json!([])))
        .await
        .expect(201);
    assert_eq!(decimal(&deposit["amount_on_account"]), dec("20"));
    let refused = owner
        .post(
            &format!("{PAYMENTS}/{}/apply-on-account", id_of(&deposit)),
            json!({"invoice_id": other_invoice, "amount": "20.00", "applied_on": "2026-09-02"}),
        )
        .await;
    assert_eq!(refused.status(), 400);
    assert_eq!(
        refused.detail(),
        "Choose an invoice for the selected customer."
    );
    assert_receivables(&owner, &[(&invoice_id, "115"), (&other_invoice, "115")]).await;
    assert_balances(&owner, &[("2300", "-20")]).await;
}

#[actix_web::test]
async fn test_supplier_payment_requires_full_allocation_and_keeps_exchange_difference() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier = json!({"name": "Allocation Supplier", "default_currency": "USD"});
    let supplier = owner.post("/api/v1/suppliers", supplier).await.expect(201);
    let mut allocations = Vec::new();
    for (reference, rate) in [("Allocation 1", "18"), ("Allocation 2", "19")] {
        let bill = json!({
            "supplier_id": supplier["id"],
            "supplier_ref": reference,
            "issue_date": "2026-09-01",
            "currency": "USD",
            "fx_to_zar": rate,
            "lines": [{"description": "Supplier stock", "qty": 1, "unit_amount": "100.00"}],
        });
        let bill = owner.post("/api/v1/bills", bill).await.expect(201);
        allocations.push(json!({"document_id": bill["id"], "amount": "100"}));
    }
    let pay = async |amount: &str| {
        let body = json!({
            "direction": "out",
            "party_id": supplier["id"],
            "paid_on": "2026-09-02",
            "currency": "USD",
            "fx_to_zar": "20",
            "allocations": allocations,
            "amount": amount,
        });
        owner.post(PAYMENTS, body).await
    };
    let refused = pay("201.00").await;
    assert_eq!(refused.status(), 400);
    assert_eq!(refused.detail(), "Allocate the full amount to bills.");
    let paid = pay("200.00").await.expect(201);
    assert_eq!(decimal(&paid["fx_gain_loss_zar"]), dec("-300"));
    assert_balances(&owner, &[("1100", "-4000"), ("2100", "0"), ("6100", "300")]).await;

    owner
        .post(
            &format!("{PAYMENTS}/{}/void", id_of(&paid)),
            json!({"reason": "Use the corrected statement"}),
        )
        .await
        .expect(200);
    assert_balances(&owner, &[("1100", "0"), ("2100", "-3700"), ("6100", "0")]).await;
}

#[actix_web::test]
async fn test_account_ledger_names_the_party_of_a_multi_document_receipt() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = create_customer(&owner, "Ledger Party Customer").await;
    let first = invoice(&owner, &customer).await;
    let second = invoice(&owner, &customer).await;
    let payment = json!({
        "direction": "in",
        "party_id": customer,
        "amount": "230.00",
        "currency": "ZAR",
        "paid_on": "2026-09-02",
        "allocations": [
            {"document_id": first, "amount": "115.00"},
            {"document_id": second, "amount": "115.00"},
        ],
    });
    let paid = owner.post(PAYMENTS, payment).await.expect(201);
    let bank = &account_ids(&owner).await["1100"];
    let ledger = owner
        .get(&format!(
            "/api/v1/accounts/{bank}/ledger?from=2026-09-02&to=2026-09-02"
        ))
        .await
        .expect(200);
    let entry = row(&ledger["items"], "document_id", id_of(&paid));
    assert_eq!(entry["party"], "Ledger Party Customer");
    assert_eq!(decimal(&entry["debit_zar"]), dec("230.00"));
}
