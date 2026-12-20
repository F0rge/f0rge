//! What Python's tests leave unsaid about customers, suppliers, price lists and sales staff,
//! or say through routes of later lanes. The expected values are the Python app's: the tests
//! that only use HTTP pass against it through the bridge.

use chrono::NaiveDate;
use firstout_backend::{
    api::price_lists::PriceListResponse,
    application::{
        customer_credit::{CreditOverride, assert_allowed},
        customers, price_lists, sales_staff,
    },
    domain::{
        canonical_json::{payload_hash, serialized_payload},
        customers::{Customer, NewCustomer},
        error::Result,
        quantity::quantity_text,
    },
    infrastructure::db::{Tx, price_lists as price_list_rows},
};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, TestApp,
    factories::{
        customers::{create_customer, customer},
        parties::create_party,
        rows::{column, insert, owner_id, pick},
        skus::insert_sku,
        stock::put_on_hand,
        values::{day, text},
    },
};

/// An invoice row with the totals that decide what is owed.
fn invoice(app: &TestApp, number: &str, customer_id: &str, change: Value) -> String {
    let mut row = json!({
        "invoice_number": number, "customer_id": customer_id, "issue_date": day(0), "due_date": null,
        "subtotal_ex_vat": "100.00", "vat_amount": "15.00", "total_inc_vat": "115.00",
        "amount_paid": "0.00", "amount_credited": "0.00", "payment_status": "unpaid",
        "vat_rate": "0.15", "is_archive": false, "reminders_paused": false,
        "prices_include_vat": true, "on_account": false, "source": "books",
    });
    let fields = row.as_object_mut().unwrap();
    fields.extend(change.as_object().unwrap().clone());
    insert(app, "tax_invoices", row)
}

#[actix_web::test]
async fn balances_count_what_is_still_owed() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let id = create_customer(&owner, "Balance customer").await;
    // Open and due later, part paid.
    invoice(
        &app,
        "BAL-1",
        &id,
        json!({"due_date": day(5), "amount_paid": "15.00"}),
    );
    // Overdue by its own date; due today is not overdue.
    invoice(
        &app,
        "BAL-2",
        &id,
        json!({"issue_date": day(-9), "due_date": day(-1)}),
    );
    invoice(&app, "BAL-3", &id, json!({"due_date": day(0)}));
    // Without a due date it counts 30 days from the issue date.
    invoice(&app, "BAL-4", &id, json!({"issue_date": day(-31)}));
    // Credited in full, and credited beyond: neither nets against the others.
    invoice(
        &app,
        "BAL-5",
        &id,
        json!({"amount_credited": "115.00", "due_date": day(-1)}),
    );
    invoice(
        &app,
        "BAL-6",
        &id,
        json!({"amount_paid": "115.00", "amount_credited": "15.00"}),
    );
    // Imported history owes nothing but is a purchase, here the newest.
    invoice(
        &app,
        "BAL-7",
        &id,
        json!({"is_archive": true, "issue_date": day(1), "due_date": day(-1)}),
    );
    let location = app.location_id(&owner, "Bedfordview").await;
    for (number, status) in [
        ("LB-1", "open"),
        ("LB-2", "ready"),
        ("LB-3", "completed"),
        ("LB-4", "cancelled"),
    ] {
        insert(
            &app,
            "laybys",
            json!({
                "layby_number": number, "customer_id": id, "location_id": location, "status": status,
                "due_date": day(30), "hold_stock": false, "subtotal_ex_vat": "100.00",
                "vat_amount": "15.00", "total_inc_vat": "115.00", "amount_paid": "10.50",
                "vat_rate": "0.15", "created_by_user_id": owner_id(&app),
            }),
        );
    }

    let detail = owner
        .get(&format!("/api/v1/customers/{id}"))
        .await
        .expect(200);
    let balances = pick(
        &detail,
        &[
            "open_invoices_count",
            "open_invoices_zar",
            "overdue_invoices_count",
            "overdue_invoices_zar",
            "last_purchase_date",
            "active_laybys_count",
            "active_laybys_zar",
        ],
    );
    assert_eq!(
        balances,
        json!({
            "open_invoices_count": 4,
            "open_invoices_zar": "445.00",
            "overdue_invoices_count": 2,
            "overdue_invoices_zar": "230.00",
            "last_purchase_date": day(1),
            "active_laybys_count": 2,
            "active_laybys_zar": "209.00",
        })
    );

    create_customer(&owner, "Nothing owed").await;
    for (filter, expected) in [
        ("overdue=true", vec!["Balance customer"]),
        ("active_layby=true", vec!["Balance customer"]),
        ("overdue=false&q=owed", vec!["Nothing owed"]),
        ("on_hold=true", vec![]),
    ] {
        let path = format!("/api/v1/customers?{filter}");
        let listed = owner.get(&path).await.expect(200);
        let names: Vec<&str> = listed
            .as_array()
            .unwrap()
            .iter()
            .map(|row| text(&row["name"]))
            .collect();
        assert_eq!(names, expected, "{filter}");
    }
}

#[actix_web::test]
async fn customer_edits_check_every_field() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let created = customer("Edited customer")
        .with("price_classification", "Stockist")
        .with("customer_type", "retail")
        .create(&owner)
        .await;
    // The classification wins over the old flag.
    assert_eq!(created["customer_type"], "trade");
    assert_eq!(created["credit_limit"], Value::Null);
    assert_eq!(created["open_invoices_zar"], "0.00");
    let path = format!("/api/v1/customers/{}", text(&created["id"]));

    for (change, status, detail) in [
        (
            json!({"price_classification": null}),
            400,
            "price_classification cannot be null",
        ),
        (
            json!({"customer_type": null}),
            400,
            "customer_type cannot be null",
        ),
        (
            json!({"price_tier": null}),
            400,
            "price_tier cannot be null",
        ),
        (json!({"on_hold": null}), 400, "on_hold cannot be null"),
        (
            json!({"price_list_id": Uuid::new_v4()}),
            404,
            "Price list not found",
        ),
    ] {
        let answer = owner.patch(&path, change.clone()).await;
        assert_eq!(
            (answer.status(), answer.detail()),
            (status, detail.into()),
            "{change}"
        );
    }

    let edit = json!({
        "name": null, "email": "a@b.test", "phone": null, "customer_type": "retail",
        "credit_limit": "1000.5", "on_hold": true, "on_hold_reason": "review",
        "payment_terms_days": 14,
    });
    let edited = owner.patch(&path, edit).await.expect(200);
    let keys = [
        "name",
        "email",
        "customer_type",
        "price_classification",
        "credit_limit",
        "on_hold",
        "payment_terms_days",
    ];
    assert_eq!(
        pick(&edited, &keys),
        json!({
            "name": "Edited customer", "email": "a@b.test", "customer_type": "retail",
            "price_classification": "Retail", "credit_limit": "1000.50", "on_hold": true,
            "payment_terms_days": 14,
        })
    );
    // Nothing changed: nothing is written.
    let same = owner
        .patch(&path, json!({"on_hold": true}))
        .await
        .expect(200);
    assert_eq!(same["updated_at"], edited["updated_at"]);

    create_customer(&owner, "Taken name").await;
    let clash = owner.patch(&path, json!({"name": "TAKEN NAME"})).await;
    assert_eq!(
        (clash.status(), clash.detail()),
        (409, "A customer with this name already exists".into())
    );
    let books = app.sign_in("books@example.com").await;
    let credit = books.patch(&path, json!({"credit_limit": "1.00"})).await;
    assert_eq!(
        (credit.status(), credit.detail()),
        (403, "Credit fields require additional permission".into())
    );
    let buyer = app.sign_in("buyer@example.com").await;
    let profile = buyer.patch(&path, json!({"email": null})).await;
    assert_eq!(
        (profile.status(), profile.detail()),
        (403, "Customer profile permission required".into())
    );
    let retired = owner
        .post(
            &format!("{path}/portal-users"),
            json!({"email": " A@B.test ", "password": "longenough"}),
        )
        .await;
    assert_eq!(
        (retired.status(), retired.detail()),
        (
            400,
            "Invite customers to sign in with Clerk; temporary passwords are retired".into()
        )
    );
}

/// Each edit writes only its own fields: see "Updating a row" in the conventions.
#[actix_web::test]
async fn edits_survive_each_other() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = create_customer(&owner, "Overtaken").await;
    let path = format!("/api/v1/customers/{customer_id}");
    app.overtake(
        &format!("UPDATE customers SET on_hold = true WHERE id = '{customer_id}'"),
        owner.patch(&path, json!({"phone": "0820000000"})),
    )
    .await;
    let after = owner.get(&path).await.expect(200);
    assert_eq!(
        (&after["on_hold"], &after["phone"]),
        (&json!(true), &json!("0820000000"))
    );

    let supplier = create_party(&owner, "suppliers", json!({"name": "Overtaken"})).await;
    let supplier_id = text(&supplier["id"]);
    let path = format!("/api/v1/suppliers/{supplier_id}");
    app.overtake(
        &format!("UPDATE suppliers SET is_archived = true WHERE id = '{supplier_id}'"),
        owner.patch(&path, json!({"address": "Elsewhere"})),
    )
    .await;
    let after = owner.get(&path).await.expect(200);
    assert_eq!(
        (&after["is_archived"], &after["address"]),
        (&json!(true), &json!("Elsewhere"))
    );
}

#[actix_web::test]
async fn supplier_details_are_tidied_and_checked() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let body = json!({
        "name": "Milano Mobili", "default_currency": " eu", "vat_number": "it 498-765",
        "address": "  ",
    });
    let supplier = create_party(&owner, "suppliers", body).await;
    let keys = [
        "name",
        "default_currency",
        "vat_number",
        "address",
        "is_archived",
    ];
    assert_eq!(
        pick(&supplier, &keys),
        json!({"name": "Milano Mobili", "default_currency": "EU", "vat_number": "IT498765",
               "address": null, "is_archived": false})
    );
    let path = format!("/api/v1/suppliers/{}", text(&supplier["id"]));
    create_party(&owner, "suppliers", json!({"name": "Other"})).await;
    for (change, status, detail) in [
        (json!({"name": null}), 400, "Supplier name is required"),
        (json!({"name": "   "}), 400, "Supplier name is required"),
        (
            json!({"name": " OTHER "}),
            409,
            "A supplier with this name already exists",
        ),
        (
            json!({"default_currency": null}),
            400,
            "Currency cannot be cleared",
        ),
    ] {
        let answer = owner.patch(&path, change.clone()).await;
        assert_eq!(
            (answer.status(), answer.detail()),
            (status, detail.into()),
            "{change}"
        );
    }
    for wrong in [
        json!({"default_currency": "euro"}),
        json!({"default_currency": "E1R"}),
        json!({"name": ""}),
        json!({"colour": "red"}),
    ] {
        assert_eq!(
            owner.patch(&path, wrong.clone()).await.status(),
            422,
            "{wrong}"
        );
    }
    let edit = json!({"name": " Milano ", "default_currency": "zar", "vat_number": "-"});
    let edited = owner.patch(&path, edit).await.expect(200);
    assert_eq!(
        pick(&edited, &keys),
        json!({"name": "Milano", "default_currency": "ZAR", "vat_number": null, "address": null,
               "is_archived": false})
    );
    let twice = owner
        .post("/api/v1/suppliers", json!({"name": "milano"}))
        .await;
    assert_eq!(twice.status(), 409);

    let archive = format!("{path}/archive");
    let archived = owner.patch(&archive, json!({"is_archived": true})).await;
    assert_eq!(archived.expect(200)["is_archived"], true);
    let refused = owner.patch(&path, json!({"address": "x"})).await;
    assert_eq!(
        (refused.status(), refused.detail()),
        (
            409,
            "Restore the supplier before editing its account".into()
        )
    );
    let counts = owner.get("/api/v1/suppliers/archive-counts").await;
    let counts = counts.expect(200);
    assert_eq!(counts["archived"], 1);
    let options = owner.get("/api/v1/suppliers/options?archived=true").await;
    assert_eq!(
        options.expect(200),
        json!([{"id": supplier["id"], "name": "Milano", "default_currency": "ZAR", "is_archived": true}])
    );
}

async fn refused(client: &Client, method: &str, path: &str, body: Value) -> (u16, Value) {
    let answer = match method {
        "PATCH" => client.patch(path, body).await,
        "PUT" => client.put(path, body).await,
        "DELETE" => client.delete(path).await,
        _ => client.post(path, body).await,
    };
    (answer.status(), answer.json()["detail"].clone())
}

#[actix_web::test]
async fn price_lists_hold_reviewed_prices() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sku_id = insert_sku(&app, "PL-ITEM").to_string();
    put_on_hand(&app, &sku_id, "Kramerville", "2", "50.00");
    put_on_hand(&app, &sku_id, "Bedfordview", "6", "90.00");
    const LISTS: &str = "/api/v1/price-lists";
    let body = json!({"name": "Cin7 Tier 3"});
    let cin7 = owner.post(LISTS, body).await.expect(201);
    assert_eq!(cin7["is_cin7_generated"], true);
    let list = owner.post(LISTS, json!({"name": "Friends"})).await;
    let list = list.expect(201);
    assert_eq!(
        (&list["items"], &list["is_cin7_generated"]),
        (&json!([]), &json!(false))
    );
    let path = format!("{LISTS}/{}", text(&list["id"]));
    let cin7_path = format!("{LISTS}/{}", text(&cin7["id"]));
    let policy = "Use a staff-managed price list to require listed prices at the till";
    let taken = "A price list with this name already exists";

    assert_eq!(
        refused(&owner, "POST", LISTS, json!({"name": "Friends"})).await,
        (409, taken.into())
    );
    let required = json!({"name": "Cin7 Retail", "till_require_listed_price": true});
    assert_eq!(
        refused(&owner, "POST", LISTS, required).await,
        (409, policy.into())
    );
    let required = json!({"name": "Cin7 Tier 3", "till_require_listed_price": true});
    assert_eq!(
        refused(&owner, "PATCH", &cin7_path, required).await,
        (409, policy.into())
    );
    assert_eq!(
        refused(&owner, "PATCH", &cin7_path, json!({"name": "Friends"})).await,
        (409, taken.into())
    );

    let items = format!("{path}/items");
    let unknown = json!({"sku_id": Uuid::new_v4(), "unit_ex_vat": "1"});
    assert_eq!(
        refused(&owner, "PUT", &items, unknown).await,
        (404, "SKU not found".into())
    );
    let free = json!({"sku_id": sku_id, "unit_ex_vat": "0"});
    assert_eq!(owner.put(&items, free).await.status(), 422);
    // The average cost is (2 x 50 + 6 x 90) / 8 = 80.
    for (unit, below) in [("79.99", true), ("80", false)] {
        let item = json!({"sku_id": sku_id, "unit_ex_vat": unit});
        let priced = owner.put(&items, item).await.expect(200);
        let unit: Decimal = unit.parse().unwrap();
        assert_eq!(
            priced["items"],
            json!([{"sku_id": sku_id, "our_ref": "PL-ITEM", "unit_ex_vat": format!("{unit:.2}"),
                    "below_average_cost": below}])
        );
    }
    let renamed = json!({"name": "Old friends", "till_require_listed_price": true});
    let renamed = owner.patch(&path, renamed).await.expect(200);
    assert_eq!(renamed["till_require_listed_price"], true);
    // Left out, the switch stays.
    let kept = owner.patch(&path, json!({"name": "Old friends"})).await;
    assert_eq!(kept.expect(200)["till_require_listed_price"], true);

    let item = format!("{items}/{sku_id}");
    let emptied = owner.delete(&item).await.expect(200);
    assert_eq!(emptied["items"], json!([]));
    assert_eq!(
        refused(&owner, "DELETE", &item, Value::Null).await,
        (404, "Price list item not found".into())
    );
    let archive = format!("{path}/archive");
    let archived = owner.patch(&archive, json!({"is_archived": true})).await;
    assert_eq!(archived.expect(200)["is_archived"], true);
    assert_eq!(
        refused(&owner, "PATCH", &path, json!({"name": "New"})).await,
        (
            409,
            "Restore the price list before editing its prices".into()
        )
    );
    let assign = json!({"name": "Archived list", "price_list_id": list["id"]});
    assert_eq!(
        refused(&owner, "POST", "/api/v1/customers", assign).await,
        (
            400,
            "Restore the price list before assigning it to a customer".into()
        )
    );
}

#[actix_web::test]
async fn sales_staff_fields_are_checked() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    const STAFF: &str = "/api/v1/sales-staff";
    let hired = owner
        .post(STAFF, json!({"name": " Zola ", "short_name": "  "}))
        .await
        .expect(201);
    let keys = ["name", "short_name", "commission_rate", "is_active"];
    assert_eq!(
        pick(&hired, &keys),
        json!({"name": "Zola", "short_name": null, "commission_rate": "0.00", "is_active": true})
    );
    let path = format!("{STAFF}/{}", text(&hired["id"]));
    assert_eq!(
        refused(&owner, "PATCH", &path, json!({"is_active": null})).await,
        (400, "is_active must not be null".into())
    );
    for wrong in [
        json!({"commission_rate": "100.01"}),
        json!({"commission_rate": "-1"}),
        json!({"commission_rate": "1.234"}),
        json!({"name": "  "}),
        json!({"email": "x"}),
    ] {
        assert_eq!(
            owner.patch(&path, wrong.clone()).await.status(),
            422,
            "{wrong}"
        );
    }
    assert_eq!(owner.get(&format!("{STAFF}?status=x")).await.status(), 422);
    let quote = json!({
        "quote_number": "Q-NAMED", "customer_id": create_customer(&owner, "Quoted").await,
        "status": "draft", "subtotal_ex_vat": "0.00", "vat_amount": "0.00", "total_inc_vat": "0.00",
        "created_by_user_id": owner_id(&app), "prices_include_vat": true, "vat_rate": "0.15",
        "sales_staff_id": hired["id"],
    });
    insert(&app, "quotes", quote);
    assert_eq!(
        refused(&owner, "DELETE", &path, Value::Null).await,
        (
            409,
            "This colleague is named on invoices or quotes. Deactivate them instead.".into()
        )
    );
}

/// Python's `DraftRepriceService`: drafts only, keeping discounts and the draft's own rate.
#[actix_web::test]
async fn a_reprice_changes_drafts_and_nothing_else() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sku_id = insert_sku(&app, "REPRICE").to_string();
    app.sql(
        "UPDATE skus SET retail_ex_vat = 100, decorator_ex_vat = 80.005 WHERE id = $1::uuid",
        &[&sku_id],
    );
    let customer_id = create_customer(&owner, "Repriced").await;
    let document = |number: &str, status: &str| {
        let quote = json!({
            "quote_number": number, "customer_id": customer_id, "status": status,
            "subtotal_ex_vat": "180.00", "vat_amount": "25.20", "total_inc_vat": "205.20",
            "created_by_user_id": owner_id(&app), "prices_include_vat": true, "vat_rate": "0.14",
            "updated_at": "2026-01-01T00:00:00",
        });
        let quote = insert(&app, "quotes", quote);
        let line = json!({
            "quote_id": quote, "sku_id": sku_id, "qty": 2, "unit_ex_vat": "100.00",
            "description": "Chair", "discount_percent": "10.00",
        });
        let line = insert(&app, "quote_lines", line);
        (quote, line)
    };
    let (draft, draft_line) = document("Q-DRAFT", "draft");
    let (sent, sent_line) = document("Q-SENT", "sent");
    let path = format!("/api/v1/customers/{customer_id}");

    let reclassified = owner
        .patch(&path, json!({"price_classification": "Decorator"}))
        .await
        .expect(200);
    assert_eq!(
        pick(
            &reclassified,
            &["draft_quote_count", "draft_sales_order_count"]
        ),
        json!({"draft_quote_count": 1, "draft_sales_order_count": 0})
    );
    assert_eq!(
        column(&app, "quote_lines", "unit_ex_vat", &draft_line),
        "100.00"
    );

    let reprice = format!("{path}/reprice-drafts");
    let done = json!({"quotes": 1, "sales_orders": 0});
    assert_eq!(owner.post(&reprice, Value::Null).await.expect(200), done);
    let totals = |id: &str| {
        ["subtotal_ex_vat", "vat_amount", "total_inc_vat", "vat_rate"]
            .map(|name| column(&app, "quotes", name, id))
    };
    // 2 x 80.01 less 10% at 14%.
    assert_eq!(
        column(&app, "quote_lines", "unit_ex_vat", &draft_line),
        "80.01"
    );
    assert_eq!(totals(&draft), ["144.02", "20.16", "164.18", "0.1400"]);
    assert_eq!(
        column(&app, "quotes", "prices_include_vat", &draft),
        "false"
    );
    assert_eq!(
        column(&app, "quote_lines", "unit_ex_vat", &sent_line),
        "100.00"
    );
    assert_eq!(totals(&sent), ["180.00", "25.20", "205.20", "0.1400"]);

    // Again: nothing differs, so nothing is written.
    let stamp = column(&app, "quotes", "updated_at", &draft);
    assert_eq!(owner.post(&reprice, Value::Null).await.expect(200), done);
    assert_eq!(column(&app, "quotes", "updated_at", &draft), stamp);
}

#[actix_web::test]
async fn a_reprice_writes_only_the_changed_columns() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sku = insert_sku(&app, "DIRTY-COLUMNS").to_string();
    app.sql(
        "UPDATE skus SET decorator_ex_vat = 100 WHERE id = $1::uuid",
        &[&sku],
    );
    let customer = create_customer(&owner, "Repriced").await;
    let path = format!("/api/v1/customers/{customer}");
    owner
        .patch(&path, json!({"price_classification": "Decorator"}))
        .await
        .expect(200);
    let quote = insert(
        &app,
        "quotes",
        json!({
            "quote_number": "Q-CHANGED", "customer_id": customer, "status": "draft",
            "subtotal_ex_vat": "100.00", "vat_amount": "15.00", "total_inc_vat": "115.00",
            "created_by_user_id": owner_id(&app), "prices_include_vat": true, "vat_rate": "0.15",
        }),
    );
    let line = insert(
        &app,
        "quote_lines",
        json!({
            "quote_id": quote, "sku_id": sku, "qty": 1, "unit_ex_vat": "99.00",
            "description": "Chair", "discount_percent": "0.00",
        }),
    );
    app.sql(
        "CREATE FUNCTION reject_unchanged_reprice() RETURNS trigger LANGUAGE plpgsql
             AS $$ BEGIN RAISE EXCEPTION 'a column outside the reprice was written'; END $$",
        &[],
    );
    // UPDATE OF fires when the column is assigned, even if its value stays equal.
    app.sql(
        "CREATE TRIGGER keep_warning BEFORE UPDATE OF price_warning ON quote_lines
             FOR EACH ROW EXECUTE FUNCTION reject_unchanged_reprice()",
        &[],
    );
    app.sql("CREATE TRIGGER keep_totals BEFORE UPDATE OF subtotal_ex_vat, vat_amount, total_inc_vat ON quotes
             FOR EACH ROW EXECUTE FUNCTION reject_unchanged_reprice()", &[]);
    let reply = owner
        .post(&format!("{path}/reprice-drafts"), Value::Null)
        .await;
    assert_eq!(reply.expect(200), json!({"quotes": 1, "sales_orders": 0}));
    assert_eq!(column(&app, "quote_lines", "unit_ex_vat", &line), "100.00");
    assert_eq!(
        column(&app, "quotes", "prices_include_vat", &quote),
        "false"
    );
}

/// `sale_line_pricing::test_draft_reprice_keeps_legacy_net_order_lines` with the SKUs written
/// as rows: a draft order line from before discounts were kept (NULL) has a net unit.
#[actix_web::test]
async fn a_reprice_keeps_the_net_unit_of_old_order_lines() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer_id = create_customer(&owner, "Old order").await;
    let order = json!({
        "so_number": "SO-OLD", "customer_id": customer_id, "hold_stock": false,
        "awaiting_stock": false, "status": "draft", "subtotal_ex_vat": "130.00",
        "vat_amount": "19.50", "total_inc_vat": "149.50", "vat_rate": "0.15",
        "amount_paid": "0.00", "prices_include_vat": true, "is_archive": false,
    });
    let order = insert(&app, "sales_orders", order);
    let line = |our_ref: &str, unit: &str, discount: Value| {
        let sku_id = insert_sku(&app, our_ref).to_string();
        app.sql(
            "UPDATE skus SET retail_ex_vat = 100 WHERE id = $1::uuid",
            &[&sku_id],
        );
        let row = json!({
            "sales_order_id": order, "sku_id": sku_id, "qty": 1, "unit_ex_vat": unit,
            "discount_percent": discount, "description": "Line", "held_qty": 0,
        });
        insert(&app, "sales_order_lines", row)
    };
    let legacy = line("OLD-1", "50.00", Value::Null);
    let current = line("OLD-2", "80.00", json!("0.00"));
    let path = format!("/api/v1/customers/{customer_id}/reprice-drafts");
    assert_eq!(
        owner.post(&path, Value::Null).await.expect(200),
        json!({"quotes": 0, "sales_orders": 1})
    );
    let unit = |id: &str| column(&app, "sales_order_lines", "unit_ex_vat", id);
    assert_eq!(
        (unit(&legacy), unit(&current)),
        (json!("50.00"), json!("100.00"))
    );
    let totals = ["subtotal_ex_vat", "vat_amount", "total_inc_vat"]
        .map(|name| column(&app, "sales_orders", name, &order));
    assert_eq!(totals, ["150.00", "22.50", "172.50"]);
}

#[actix_web::test]
async fn commission_counts_invoices_returns_and_credit_notes() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let hire = |name: &str, rate: &str, active: bool| {
        let row = json!({"name": name, "commission_rate": rate, "is_active": active});
        insert(&app, "sales_staff", row)
    };
    let thandi = hire("Thandi", "2.50", true);
    let left = hire("left long ago", "1.00", false);
    let gone = hire("Gone", "5.00", false);
    let customer_id = create_customer(&owner, "Commission customer").await;
    let sold = |number: &str, day: &str, staff: Option<&str>, archive: bool| {
        let row = json!({"issue_date": day, "sales_staff_id": staff, "is_archive": archive});
        invoice(&app, number, &customer_id, row)
    };
    let line = |invoice_id: &str, quantity: i64, ex_vat: &str, excluded: bool| {
        let row = json!({
            "invoice_id": invoice_id, "description": "Line", "qty": quantity, "unit_ex_vat": ex_vat,
            "ex_vat": ex_vat, "inc_vat": ex_vat, "vat_amount": "0.00", "sort_order": 0,
            "till_no_stock_required": false, "exclude_from_commission": excluded,
        });
        let mut row = row;
        row["id"] = json!(Uuid::new_v4());
        let id = text(&row["id"]).to_owned();
        app.sql(
            "INSERT INTO invoice_lines (id, invoice_id, description, qty, unit_ex_vat, ex_vat, inc_vat,
                 vat_amount, sort_order, till_no_stock_required, exclude_from_commission)
             SELECT id, invoice_id, description, qty, unit_ex_vat, ex_vat, inc_vat, vat_amount,
                 sort_order, till_no_stock_required, exclude_from_commission
             FROM jsonb_populate_record(NULL::invoice_lines, $1::jsonb)",
            &[&row.to_string()],
        );
        id
    };
    let credit = |number: &str, invoice_id: &str, day: &str| {
        let row = json!({
            "credit_note_number": number, "invoice_id": invoice_id, "issue_date": day,
            "subtotal_ex_vat": "1.00", "vat_amount": "0.00", "total_inc_vat": "1.00", "vat_rate": "0.15",
        });
        insert(&app, "credit_notes", row)
    };
    let first = sold("C-1", "2026-02-28", Some(&thandi), false);
    let chairs = line(&first, 3, "1000.00", false);
    line(&first, 1, "250.00", true);
    let old = sold("C-0", "2026-01-31", Some(&left), false);
    line(&old, 1, "400.00", false);
    let nobodys = sold("C-2", "2026-02-01", None, false);
    line(&nobodys, 1, "99.99", false);
    sold("C-3", "2026-02-02", Some(&thandi), false);
    let imported = sold("C-4", "2026-02-02", Some(&thandi), true);
    line(&imported, 1, "5000.00", false);
    // Two of three chairs returned; the old invoice credited in full, a month later.
    let note = credit("CN-1", &first, "2026-02-28");
    let location = app.location_id(&owner, "Bedfordview").await;
    let returned = json!({
        "return_number": "R-1", "invoice_id": first, "location_id": location, "credit_note_id": note,
        "reason": "other", "disposition": "restock", "status": "completed",
        "created_by_user_id": owner_id(&app),
    });
    let returned = insert(&app, "stock_returns", returned);
    insert(
        &app,
        "stock_return_lines",
        json!({"return_id": returned, "invoice_line_id": chairs, "qty": 2}),
    );
    credit("CN-0", &old, "2026-02-01");

    let report = json!(app.tx(|tx| sales_staff::commission_report(tx, "2026-02")));
    let cut = |row: &Value| {
        let documents = row["documents"].as_array().unwrap().iter();
        let numbers: Vec<&Value> = documents.map(|document| &document["number"]).collect();
        json!([
            row["name"],
            row["invoice_count"],
            row["commissionable_ex_vat"],
            row["excluded_ex_vat"],
            row["credit_deductions"],
            row["net_commissionable"],
            row["commission"],
            numbers
        ])
    };
    let rows: Vec<Value> = report["rows"].as_array().unwrap().iter().map(cut).collect();
    assert_eq!(
        rows,
        [
            json!([
                "left long ago",
                0,
                "0.00",
                "0.00",
                "400.00",
                "-400.00",
                "-4.00",
                ["CN-0"]
            ]),
            json!([
                "Thandi",
                2,
                "1000.00",
                "250.00",
                "666.67",
                "333.33",
                "8.33",
                ["C-3", "C-1", "CN-1"]
            ]),
        ],
        "{gone} earned nothing and left"
    );
    assert_eq!(
        cut(&report["unattributed"]),
        json!([
            "Unattributed",
            1,
            "99.99",
            "0.00",
            "0.00",
            "99.99",
            "0.00",
            ["C-2"]
        ])
    );
    let totals = [
        "month",
        "from_date",
        "to_date",
        "invoice_count",
        "commissionable_ex_vat",
        "excluded_ex_vat",
        "credit_deductions",
        "net_commissionable",
        "commission",
    ];
    assert_eq!(
        pick(&report, &totals),
        json!({
            "month": "2026-02", "from_date": "2026-02-01", "to_date": "2026-02-28",
            "invoice_count": 3, "commissionable_ex_vat": "1099.99", "excluded_ex_vat": "250.00",
            "credit_deductions": "1066.67", "net_commissionable": "33.32", "commission": "4.33",
        })
    );
    let end: NaiveDate = "2026-02-28".parse().unwrap();
    assert_eq!(
        report["rows"][1]["documents"][1]["issue_date"],
        end.to_string()
    );
}

/// The digest of a list equals the hash of its whole JSON, which signed selections hold.
#[actix_web::test]
async fn a_price_digest_is_the_hash_of_the_whole_list() {
    let app = TestApp::new().await;
    let references = [
        "PLAIN-1",
        "quote\" back\\slash/",
        "é – 😀",
        "tab\tdel\u{7f}",
    ];
    let list_id = app.tx(|tx| {
        let now = tx.now();
        Ok(price_list_rows::insert(tx, "Digest – é", false, now)?.id)
    });
    let empty_id = app.tx(|tx| {
        let now = tx.now();
        Ok(price_list_rows::insert(tx, "Empty", false, now)?.id)
    });
    for (index, reference) in references.into_iter().enumerate() {
        let sku_id = insert_sku(&app, reference);
        put_on_hand(&app, &sku_id.to_string(), "Kramerville", "3", "10.0050");
        let unit = Decimal::new(999 + index as i64, 2);
        app.tx(|tx| price_lists::upsert_item(tx, list_id, sku_id, unit));
    }
    let lists = app.tx(|tx| price_lists::list_by_ids(tx, &[list_id, empty_id]));
    assert_eq!(lists.len(), 2);

    let (mut headers, mut expected) = (Vec::new(), Vec::new());
    for list in lists {
        let (created, updated) = (list.list.created_at, list.list.updated_at);
        let mut whole = json!(PriceListResponse::from(list));
        let fields = whole.as_object_mut().unwrap();
        fields.remove("is_cin7_generated");
        for (name, at) in [("created_at", created), ("updated_at", updated)] {
            fields.insert(name.into(), at.to_string().replace('T', " ").into());
        }
        let items = fields["items"].as_array_mut().unwrap();
        items.sort_by_key(|item| text(&item["sku_id"]).to_owned());
        for item in items.iter_mut() {
            let unit: Decimal = text(&item["unit_ex_vat"]).parse().unwrap();
            item["unit_ex_vat"] = quantity_text(unit).into();
        }
        expected.push((
            text(&whole["id"]).to_owned(),
            items_of(&whole),
            payload_hash(&whole),
        ));
        whole["items"] = json!([]);
        let header = serialized_payload(&whole);
        let (before, after) = header.split_once("\"items\":[]").unwrap();
        headers.push(json!({
            "id": whole["id"], "prefix": format!("{before}\"items\":["), "suffix": format!("]{after}"),
        }));
    }
    let headers = Value::Array(headers);
    let digests = app.tx(|tx| {
        let team_id = tx.team_id()?;
        Ok(price_list_rows::workspace_price_digests(
            tx, team_id, &headers,
        )?)
    });
    let mut found: Vec<_> = digests
        .into_iter()
        .map(|digest| (digest.id.to_string(), digest.item_count, digest.revision))
        .collect();
    found.sort();
    expected.sort();
    assert_eq!(found, expected);
}

fn items_of(list: &Value) -> i64 {
    list["items"].as_array().unwrap().len() as i64
}

#[actix_web::test]
async fn credit_is_refused_until_someone_may_override_it() {
    let app = TestApp::new().await;
    let held = app.tx(|tx| customers::create(tx, &NewCustomer::named("Held")));
    let held = Customer {
        on_hold: true,
        credit_limit: Some(Decimal::from(200)),
        ..held.customer
    };
    invoice(&app, "CR-1", &held.id.to_string(), json!({}));
    let within = Customer {
        on_hold: false,
        ..held.clone()
    };
    let walk_in = Customer {
        name: "Walk-in customer".into(),
        ..held.clone()
    };
    let buyer = app.create_staff("credit-buyer@example.com", "buyer");
    let till = app.create_staff("credit-till@example.com", "till");
    let check = |customer: &Customer, total: i64, credit: CreditOverride<'_>| {
        let outcome: Result<Option<String>> =
            app.state().tx(Some(app.team_id()), |tx: &mut Tx<'_>| {
                assert_allowed(tx, customer, Decimal::from(total), credit)
            });
        outcome.map_err(|refusal| refusal.to_string())
    };
    let none = CreditOverride::default();
    let by = |user_id, reason| CreditOverride {
        wanted: true,
        reason,
        user_id,
    };
    let blocked = |message: &str| {
        Err(json!({"code": "customer_credit_blocked", "message": message}).to_string())
    };

    assert_eq!(check(&held, 1, none), blocked("Customer is on hold"));
    // R115 is open already.
    assert_eq!(check(&within, 85, none), Ok(None));
    assert_eq!(
        check(&within, 86, none),
        blocked("Customer exceeds credit limit")
    );
    assert_eq!(check(&walk_in, 9999, none), Ok(None));
    assert_eq!(
        check(&held, 9999, by(Some(buyer), Some(" paid by EFT "))),
        Ok(Some("credit override: paid by EFT".into()))
    );
    assert_eq!(
        check(&held, 1, by(Some(buyer), Some("  "))),
        Err("credit_override_reason is required".into())
    );
    for user in [Some(till), None] {
        assert_eq!(
            check(&held, 1, by(user, Some("please"))),
            Err("Credit override permission required".into())
        );
    }
}
