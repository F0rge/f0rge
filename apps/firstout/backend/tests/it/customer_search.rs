//! Customer search and duplicate lookup.

use std::collections::{BTreeMap, BTreeSet};

use actix_web::http::Method;
use serde_json::{Value, json};

use crate::support::{
    Client, Response, TestApp,
    factories::{parties::create_party, values::text},
};

async fn sipho(client: &Client) -> Value {
    let body = json!({
        "name": "Sipho Dlamini",
        "email": "sipho.dlamini@firstout.test",
        "phone": "082 123 4567",
    });
    create_party(client, "customers", body).await
}

async fn lindiwe(client: &Client) -> Value {
    let body = json!({
        "name": "Lindiwe Nkosi",
        "email": "lindiwe@other.test",
        "phone": "+27 (71) 555-0199",
    });
    create_party(client, "customers", body).await
}

async fn ids_for(client: &Client, query: &str) -> BTreeSet<String> {
    let request = client
        .request(Method::GET, "/api/v1/customers")
        .query(&[("q", query)]);
    let found = request.send().await.expect(200);
    let found = found.as_array().unwrap().iter();
    found.map(|row| text(&row["id"]).to_owned()).collect()
}

async fn duplicates(client: &Client, pairs: &[(&str, &str)]) -> Response {
    let request = client
        .request(Method::GET, "/api/v1/customers/duplicates")
        .query(pairs);
    request.send().await
}

#[actix_web::test]
async fn test_search_matches_name_email_and_sa_phone_formats() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sipho = text(&sipho(&owner).await["id"]).to_owned();
    let lindiwe = text(&lindiwe(&owner).await["id"]).to_owned();
    let stored = app.value(
        "SELECT to_jsonb(phone_national) AS value FROM customers WHERE id = $1::uuid",
        &[&sipho],
    );
    assert_eq!(stored, "821234567");

    for query in [
        "sipho",
        "DLAMINI",
        "sipho.dlamini@firstout",
        "0821234567",
        "082 123 4567",
        "+27 82 123 4567",
        "+27821234567",
        "27821234567",
        "(082) 123-4567",
        "082-123-4567",
        "123 4567",
    ] {
        let found = ids_for(&owner, query).await;
        assert_eq!(found, BTreeSet::from([sipho.clone()]), "{query}");
    }
    for query in ["OTHER.TEST", "0715550199", "+27715550199", "(071) 555-0199"] {
        let found = ids_for(&owner, query).await;
        assert_eq!(found, BTreeSet::from([lindiwe.clone()]), "{query}");
    }
    assert!(!ids_for(&owner, "nomatchxyz").await.contains(&sipho));
    let percent = ids_for(&owner, "%").await;
    assert!(!percent.contains(&sipho));
    assert!(!percent.contains(&lindiwe));
}

#[actix_web::test]
async fn test_duplicates_match_folded_name_email_and_phone() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sipho = sipho(&owner).await;
    lindiwe(&owner).await;

    let by_name = duplicates(&owner, &[("name", "  sipho   dlamini  ")]).await;
    assert_eq!(
        by_name.expect(200),
        json!([{
            "id": sipho["id"],
            "name": "Sipho Dlamini",
            "is_archived": false,
            "email": "sipho.dlamini@firstout.test",
            "phone": "082 123 4567",
            "matched_fields": ["name"],
        }])
    );

    let by_email = duplicates(&owner, &[("email", "Sipho.Dlamini@Firstout.Test")])
        .await
        .expect(200);
    assert_eq!(by_email[0]["id"], sipho["id"]);
    assert_eq!(by_email[0]["matched_fields"], json!(["email"]));

    for phone in [
        "+27 82 123 4567",
        "27821234567",
        "(082) 123-4567",
        "0027821234567",
    ] {
        let by_phone = duplicates(&owner, &[("phone", phone)]).await;
        assert_eq!(by_phone.status(), 200, "{phone}");
        let body = by_phone.json();
        let [only] = body.as_array().unwrap().as_slice() else {
            panic!("{phone}: {body}")
        };
        assert_eq!(only["id"], sipho["id"], "{phone}");
        assert_eq!(only["matched_fields"], json!(["phone"]));
    }

    let both = duplicates(
        &owner,
        &[("name", "Lindiwe Nkosi"), ("phone", "0821234567")],
    )
    .await
    .expect(200);
    let fields: BTreeMap<&str, &Value> = both
        .as_array()
        .unwrap()
        .iter()
        .map(|row| (text(&row["name"]), &row["matched_fields"]))
        .collect();
    assert_eq!(
        json!(fields),
        json!({"Lindiwe Nkosi": ["name"], "Sipho Dlamini": ["phone"]})
    );

    let empty = owner.get("/api/v1/customers/duplicates").await;
    assert_eq!(empty.expect(200), json!([]));

    let missing = [
        ("name", "Nobody Here"),
        ("email", "nope@example.com"),
        ("phone", "0830000000"),
    ];
    assert_eq!(duplicates(&owner, &missing).await.expect(200), json!([]));
}

#[actix_web::test]
async fn test_exact_name_duplicate_is_a_clear_conflict() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    create_party(&owner, "customers", json!({"name": "Sipho Dlamini"})).await;
    let clash = owner
        .post("/api/v1/customers", json!({"name": "sipho dlamini"}))
        .await;
    assert_eq!(clash.status(), 409);
    assert_eq!(clash.detail(), "A customer with this name already exists");

    create_party(&owner, "customers", json!({"name": "Sipho  Dlamini"})).await;
    let warned = duplicates(&owner, &[("name", "Sipho Dlamini")])
        .await
        .expect(200);
    let warned = warned.as_array().unwrap();
    assert_eq!(warned.len(), 2);
    assert!(
        warned
            .iter()
            .all(|row| row["matched_fields"] == json!(["name"]))
    );
}
