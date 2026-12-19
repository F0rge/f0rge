//! Quotes edited like the till: replace, delete, price preview, and conversion at the till.

use actix_web::http::Method;
use chrono::{Days, NaiveDate, Utc};
use firstout_backend::domain::time::shop_date;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, TestApp,
    factories::{
        customers::retail_customer,
        record_workspace::{execute, prepare},
        till::{BASKET, HELD, SALES, basket, fill_basket, line, stocked},
        values::decimal,
    },
};

const QUOTES: &str = "/api/v1/quotes";

fn id(record: &Value) -> &str {
    record["id"].as_str().unwrap()
}

fn path_of(quote: &Value) -> String {
    format!("{QUOTES}/{}", id(quote))
}

/// Two of a SKU at 10% off. `extra` adds fields of `QuoteCreate`.
async fn quote(client: &Client, customer_id: &str, sku_id: &str, extra: &[(&str, &str)]) -> Value {
    let mut body = json!({"customer_id": customer_id, "lines": [line(sku_id, 2, "10")]});
    for (field, value) in extra {
        body[*field] = json!(value);
    }
    client.post(QUOTES, body).await.expect(201)
}

async fn workspace(client: &Client, lifecycle: &str) -> Vec<Value> {
    let found = client
        .post(
            "/api/v1/record-workspaces/quotes/query",
            json!({
                "q": "",
                "lifecycle": lifecycle,
                "match": "all",
                "filters": [],
                "limit": 100,
                "offset": 0,
            }),
        )
        .await
        .expect(200);
    found["items"].as_array().unwrap().clone()
}

/// The day the app calls today.
fn today() -> NaiveDate {
    shop_date(Utc::now())
}

#[actix_web::test]
async fn test_replace_preview_and_delete_an_open_quote() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location = app.location_id(&owner, "Bedfordview").await;
    let sofa = stocked(&owner, "QC-SOFA", &location).await;
    let lamp = stocked(&owner, "QC-LAMP", &location).await;
    let customer = retail_customer(&owner, "Quote replace").await;
    let thandi = owner
        .post("/api/v1/sales-staff", json!({"name": "Thandi"}))
        .await
        .expect(201);

    let today = today();
    let created = quote(&owner, &customer, &sofa, &[("sales_staff_id", id(&thandi))]).await;
    assert_eq!(created["valid_until"], (today + Days::new(14)).to_string());
    assert_eq!(created["issue_date"], today.to_string());
    assert_eq!(created["sales_staff_id"], thandi["id"]);

    let lines = json!([line(&sofa, 3, "10"), line(&lamp, 1, "0")]);
    let preview = owner
        .post(
            &format!("{QUOTES}/preview"),
            json!({"customer_id": customer, "quote_id": created["id"], "lines": lines}),
        )
        .await
        .expect(200);

    let valid_until = (today + Days::new(30)).to_string();
    let path = path_of(&created);
    let body = owner
        .put(
            &path,
            json!({
                "customer_id": customer,
                "lines": lines,
                "notes": "Delivery in March",
                "internal_note": "  Call before delivery  ",
                "valid_until": valid_until,
            }),
        )
        .await
        .expect(200);
    let quantities: Vec<&Value> = body["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| &line["qty"])
        .collect();
    assert_eq!(quantities, [3, 1]);
    assert_eq!(body["notes"], "Delivery in March");
    assert_eq!(body["internal_note"], "Call before delivery");
    assert_eq!(body["valid_until"], valid_until);
    // PUT replaces the whole quote: the omitted colleague is cleared.
    assert_eq!(body["sales_staff_id"], Value::Null);
    // The preview priced the cart exactly as saving it did.
    for total in ["total_inc_vat", "subtotal_ex_vat"] {
        assert_eq!(decimal(&preview[total]), decimal(&body[total]), "{total}");
    }

    // PATCH still changes only what it sends.
    let patched = owner
        .patch(&path, json!({"sales_staff_id": thandi["id"]}))
        .await
        .expect(200);
    assert_eq!(patched["notes"], "Delivery in March");
    assert_eq!(patched["sales_staff_id"], thandi["id"]);

    owner
        .patch(
            &format!("/api/v1/sales-staff/{}", id(&thandi)),
            json!({"is_active": false}),
        )
        .await
        .expect(200);
    let by_former_colleague = json!({
        "customer_id": customer,
        "lines": [line(&sofa, 2, "0")],
        "sales_staff_id": thandi["id"],
    });
    assert_eq!(owner.post(QUOTES, by_former_colleague).await.status(), 400);

    assert_eq!(owner.delete(&path).await.status(), 204);
    assert_eq!(owner.get(&path).await.status(), 404);
    assert_eq!(owner.delete(&path).await.status(), 404);
}

#[actix_web::test]
async fn test_till_sale_converts_the_quote_and_locks_it() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location = app.location_id(&owner, "Bedfordview").await;
    let sofa = stocked(&owner, "QC-CONVERT", &location).await;
    let customer = retail_customer(&owner, "Quote convert").await;
    let quoted = quote(
        &owner,
        &customer,
        &sofa,
        &[("notes", "Printed"), ("internal_note", "Staff")],
    )
    .await;
    let path = path_of(&quoted);

    let sale = json!({
        "location_id": location,
        "customer_id": customer,
        "lines": [line(&sofa, 2, "10")],
        "tender": "card",
        "quote_id": quoted["id"],
    });
    let mut unknown = sale.clone();
    unknown["quote_id"] = json!(Uuid::new_v4().to_string());
    assert_eq!(owner.post(SALES, unknown).await.status(), 404);
    assert_eq!(owner.get(&path).await.json()["status"], "draft");

    let done = owner.post(SALES, sale.clone()).await.expect(201);
    assert_eq!(done["quote_number"], quoted["quote_number"]);

    let converted = owner.get(&path).await.json();
    assert_eq!(converted["status"], "converted");
    assert_eq!(converted["converted_invoice_id"], done["invoice_id"]);
    assert_eq!(
        converted["converted_invoice_number"],
        done["invoice_number"]
    );

    // Converted quotes are read-only, cannot be deleted, and sell only once.
    let body = json!({"customer_id": customer, "lines": [line(&sofa, 2, "0")]});
    assert_eq!(owner.put(&path, body).await.status(), 409);
    assert_eq!(
        owner.patch(&path, json!({"notes": "x"})).await.status(),
        409
    );
    assert_eq!(owner.delete(&path).await.status(), 409);
    owner.post(SALES, sale).await.expect(409);

    // The standard table lists it under Converted, never under Open.
    let open = workspace(&owner, "active").await;
    assert!(open.iter().all(|row| row["id"] != quoted["id"]));
    let converted_rows = workspace(&owner, "archived").await;
    let row = converted_rows
        .iter()
        .find(|row| row["id"] == quoted["id"])
        .unwrap();
    assert_eq!(row["state"], "converted");
    assert_eq!(row["item_count"], 2);
}

#[actix_web::test]
async fn test_basket_and_held_sale_keep_the_quote() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location = app.location_id(&owner, "Bedfordview").await;
    let sofa = stocked(&owner, "QC-HOLD", &location).await;
    let customer = retail_customer(&owner, "Quote hold").await;
    let quoted = quote(&owner, &customer, &sofa, &[]).await;
    let linked = [
        ("quote_id", id(&quoted)),
        ("customer_id", customer.as_str()),
    ];
    let lines = [line(&sofa, 2, "0")];
    let filled = fill_basket(&owner, &basket(&owner, &location).await, &lines, &linked).await;
    assert_eq!(filled["quote_id"], quoted["id"]);

    let held = owner
        .post(
            HELD,
            json!({
                "id": Uuid::new_v4().to_string(),
                "location_id": location,
                "lines": lines,
                "basket_id": filled["id"],
                "quote_id": quoted["id"],
                "customer_id": customer,
            }),
        )
        .await
        .expect(201);
    assert_eq!(held["quote_id"], quoted["id"]);
    assert_eq!(basket(&owner, &location).await["quote_id"], Value::Null);

    owner
        .post(
            &format!("{HELD}/{}/resume", id(&held)),
            json!({
                "operation_id": Uuid::new_v4().to_string(),
                "location_id": location,
                "version": held["version"],
                "basket_id": filled["id"],
            }),
        )
        .await
        .expect(200);
    let resumed = owner
        .request(Method::GET, BASKET)
        .query(&[("location_id", &location)])
        .send()
        .await
        .json();
    assert_eq!(resumed["quote_id"], quoted["id"]);
}

#[actix_web::test]
async fn test_workspace_deletes_open_quotes_and_keeps_converted() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location = app.location_id(&owner, "Bedfordview").await;
    let sofa = stocked(&owner, "QC-BULK", &location).await;
    let customer = retail_customer(&owner, "Quote bulk").await;
    let keep = quote(&owner, &customer, &sofa, &[]).await;
    let drop = quote(&owner, &customer, &sofa, &[]).await;
    owner
        .post(
            SALES,
            json!({
                "location_id": location,
                "lines": [line(&sofa, 2, "10")],
                "tender": "cash",
                "quote_id": keep["id"],
            }),
        )
        .await
        .expect(201);

    let prepared = prepare(
        &owner,
        "quotes",
        json!({"ids": [keep["id"], drop["id"]], "action": "delete"}),
    )
    .await;
    let eligible: Vec<&Value> = prepared["eligible"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| &row["id"])
        .collect();
    assert_eq!(eligible, [&drop["id"]]);
    assert_eq!(prepared["blocked"][0]["id"], keep["id"]);
    let result = execute(&owner, "quotes", &prepared).await;
    assert_eq!(result["succeeded"], json!([drop["id"]]));
    assert_eq!(owner.get(&path_of(&drop)).await.status(), 404);
    assert_eq!(owner.get(&path_of(&keep)).await.status(), 200);
}
