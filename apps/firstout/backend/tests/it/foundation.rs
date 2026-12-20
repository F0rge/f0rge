//! What no Python test covers because FastAPI or the test set-up did it: the HTTP shell,
//! the order of checks, and that the harness itself runs under tenant isolation.

use actix_web::http::Method;
use diesel::{
    RunQueryDsl, sql_query,
    sql_types::{BigInt, Numeric, Timestamptz},
};
use firstout_backend::domain::{
    quantity::Quantity,
    time::{Timestamp, UtcTimestamp},
};
use rust_decimal::Decimal;
use serde_json::json;

use crate::support::{TestApp, factories::locations::location};

const LOCATIONS: &str = "/api/v1/locations";

#[actix_web::test]
async fn required_json_preserves_the_pinned_content_type_policy() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let body = r#"{"name":"Typed location","type":"warehouse"}"#;
    for kind in ["", "text/plain", "text/json"] {
        let response = owner
            .request(Method::POST, LOCATIONS)
            .bytes(kind, body)
            .send()
            .await;
        assert_eq!(
            response.expect(422),
            json!({"detail":[{
                "type":"model_attributes_type", "loc":["body"],
                "msg":"Input should be a valid dictionary or object to extract fields from", "input":body
            }]})
        );
    }
    let created = owner
        .request(Method::POST, LOCATIONS)
        .bytes("application/vnd.firstout+json; charset=UTF-8", body)
        .send()
        .await
        .expect(201);
    assert_eq!(created["name"], "Typed location");
    for body in ["", "null"] {
        let response = owner
            .request(Method::POST, LOCATIONS)
            .bytes("application/json", body)
            .send()
            .await;
        assert_eq!(
            response.expect(422),
            json!({"detail":[{
                "type":"missing", "loc":["body"], "msg":"Field required", "input":null
            }]})
        );
    }
}

#[actix_web::test]
async fn malformed_json_diagnostics_match_the_python_decoder() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    for (body, offset, message) in [
        ("{", 1, "Expecting property name enclosed in double quotes"),
        ("[", 1, "Expecting value"),
        (
            r#"{"name":"é😀",}"#,
            13,
            "Expecting property name enclosed in double quotes",
        ),
        (
            r#"{"name":"é😀" "type":"warehouse"}"#,
            13,
            "Expecting ',' delimiter",
        ),
        ("{\"name\":\"é\nz\"}", 10, "Invalid control character at"),
        (r#"{"name":"é\q"}"#, 10, r"Invalid \escape"),
        (r#"{"name":"é\u12ZZ"}"#, 11, r"Invalid \uXXXX escape"),
        (r#"{"name":"é\u1234"#, 11, r"Invalid \uXXXX escape"),
        ("{\"name\":\"é", 8, "Unterminated string starting at"),
        (r#"{"name":"é"}:"#, 12, "Extra data"),
        ("[1,]", 3, "Expecting value"),
        ("tru", 0, "Expecting value"),
        ("[01]", 2, "Expecting ',' delimiter"),
        ("[4e+]", 2, "Expecting ',' delimiter"),
        (
            "{\"x\": 1,\n\"café\":\"a\",\n}",
            21,
            "Expecting property name enclosed in double quotes",
        ),
        (
            "\u{feff}{\"name\":\"é\",}",
            12,
            "Expecting property name enclosed in double quotes",
        ),
        (r#"  {"x" 1}"#, 7, "Expecting ':' delimiter"),
    ] {
        let response = owner
            .request(Method::POST, LOCATIONS)
            .bytes("application/json", body)
            .send()
            .await;
        assert_eq!(
            response.expect(422),
            json!({"detail":[{
                "type":"json_invalid", "loc":["body",offset], "msg":"JSON decode error",
                "input":{}, "ctx":{"error":message}
            }]}),
            "{body:?}"
        );
    }
    let response = owner
        .request(Method::POST, LOCATIONS)
        .bytes("application/json", b"{\"name\":\"\xff\"}".as_slice())
        .send()
        .await;
    assert_eq!(
        response.expect(400),
        json!({"detail":"There was an error parsing the body"})
    );
}

#[actix_web::test]
async fn a_second_business_cannot_read_or_write_the_first_ones_rows() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let home = location("Home only").create(&owner).await;
    let path = format!("{LOCATIONS}/{}", home["id"].as_str().unwrap());

    let other = app.add_team("rival");
    app.sql(
        "INSERT INTO users (id, team_id, email, password_hash, role, is_disabled, token_version, clerk_user_id, created_at, updated_at)
         VALUES (gen_random_uuid(), $1::uuid, 'rival@example.com', 'x', 'owner', false, 0, 'user_rival', now(), now())",
        &[&other.to_string()],
    );
    app.sql(
        "INSERT INTO memberships (id, user_id, team_id, role, permission_source, is_disabled, is_legacy_home, created_at, updated_at)
         SELECT gen_random_uuid(), id, team_id, 'owner', 'legacy', false, true, now(), now() FROM users WHERE email = 'rival@example.com'",
        &[],
    );
    let rival = app.sign_in("rival@example.com").await;
    assert_eq!(rival.get(LOCATIONS).await.expect(200), json!([]));
    assert_eq!(
        rival.patch(&path, json!({"name": "Taken"})).await.status(),
        404
    );
    // The same name is free in another business, and lands there.
    location("Home only").create(&rival).await;
    let owners = app.rows(
        "SELECT team_id FROM locations WHERE name = 'Home only'",
        &[],
    );
    assert_eq!(owners.len(), 2);

    // Below the code: the role the app uses sees nothing without a business.
    #[derive(diesel::QueryableByName)]
    struct Count {
        #[diesel(sql_type = BigInt)]
        count: i64,
    }
    let blind: Count = sql_query("SELECT count(*) FROM locations")
        .get_result(&mut app.app_connection())
        .unwrap();
    assert_eq!(blind.count, 0);
}

/// FastAPI: malformed JSON, then the session, then the permission, then the input.
#[actix_web::test]
async fn checks_run_in_the_order_fastapi_runs_them() {
    let app = TestApp::new().await;
    let (nobody, buyer, owner) = (
        app.anonymous(),
        app.sign_in("buyer@example.com").await,
        app.owner().await,
    );
    let malformed = |client: &crate::support::Client| {
        client
            .request(Method::POST, LOCATIONS)
            .bytes("application/json", "{bad")
    };
    let invalid = malformed(&nobody).send().await.expect(422);
    assert_eq!(
        (&invalid["detail"][0]["type"], &invalid["detail"][0]["loc"]),
        (&json!("json_invalid"), &json!(["body", 1]))
    );
    assert_eq!(nobody.post(LOCATIONS, json!({})).await.status(), 401);
    let refused = buyer.post(LOCATIONS, json!({})).await;
    assert_eq!(
        (refused.status(), refused.required_permissions),
        (403, Some(["stock.receive"].as_slice()))
    );

    let faults = owner
        .patch(&format!("{LOCATIONS}/nope"), json!({"name": ""}))
        .await
        .expect(422);
    let places: Vec<_> = faults["detail"]
        .as_array()
        .unwrap()
        .iter()
        .map(|fault| fault["loc"].clone())
        .collect();
    assert_eq!(
        places,
        [json!(["path", "location_id"]), json!(["body", "name"])]
    );
    let missing = owner
        .request(Method::POST, LOCATIONS)
        .send()
        .await
        .expect(422);
    assert_eq!(
        missing["detail"],
        json!([{"type": "missing", "loc": ["body"], "msg": "Field required", "input": null}])
    );
}

#[actix_web::test]
async fn unknown_paths_methods_and_trailing_slashes_answer_like_fastapi() {
    let app = TestApp::new().await;
    let client = app.anonymous();
    assert_eq!(
        client.get("/api/v1/nope").await.expect(404),
        json!({"detail": "Not Found"})
    );
    let wrong = client.delete(LOCATIONS).await;
    assert_eq!(wrong.expect(405), json!({"detail": "Method Not Allowed"}));
    let redirected = client.get("/api/v1/locations/?q=a").await;
    assert_eq!(
        (redirected.status(), redirected.header("location")),
        (307, Some("http://test/api/v1/locations?q=a"))
    );
    assert_eq!(
        client.get("/openapi.json").await.expect(200)["info"]["title"],
        "Firstout API"
    );
    assert!(client.get("/docs").await.text().contains("/openapi.json"));
}

/// FastAPI answers from the first route that has the path, not from all of them:
/// `fastapi/routing.py`, `APIRoute.handle`. `GET /locations` is declared before `POST`.
#[actix_web::test]
async fn a_wrong_method_is_told_the_first_routes_methods() {
    let app = TestApp::new().await;
    let wrong = app.anonymous().delete(LOCATIONS).await;
    assert_eq!((wrong.status(), wrong.header("allow")), (405, Some("GET")));
}

/// Pydantic has an error type of its own for `Literal[...]`. The sentence is the same.
#[actix_web::test]
async fn a_wrong_literal_and_a_wrong_enum_have_different_error_types() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    for (path, name, kind, expected) in [
        (
            "/api/v1/categories",
            "lifecycle",
            "literal_error",
            "'active', 'archived' or 'all'",
        ),
        (
            "/api/v1/customers/options",
            "archived",
            "literal_error",
            "'false', 'true' or 'all'",
        ),
        (
            "/api/v1/sales-staff",
            "status",
            "literal_error",
            "'active', 'inactive' or 'all'",
        ),
        (
            "/api/v1/stocktakes",
            "status",
            "enum",
            "'in_progress', 'completed' or 'cancelled'",
        ),
    ] {
        let answer = owner.get(&format!("{path}?{name}=zz")).await.expect(422);
        let wanted = json!({"detail": [{
            "type": kind,
            "loc": ["query", name],
            "msg": format!("Input should be {expected}"),
            "input": "zz",
            "ctx": {"expected": expected},
        }]});
        assert_eq!(answer, wanted, "{path}");
    }
    let body = json!({"name": "Zinc", "family": "zz"});
    let answer = owner.post("/api/v1/materials", body).await.expect(422);
    let expected = "'fabric', 'leather', 'wood', 'stone', 'metal', 'glass', 'woven' or 'other'";
    let wanted = json!({"detail": [{
        "type": "literal_error",
        "loc": ["body", "family"],
        "msg": format!("Input should be {expected}"),
        "input": "zz",
        "ctx": {"expected": expected},
    }]});
    assert_eq!(answer, wanted);
}

/// Where the first route of a path is not its `GET`, in the Python's order. One of them is the
/// first route of another path that matches too: `PATCH /till/held-sales/{held_id}`.
const NOT_GET_FIRST: [(&str, &str); 13] = [
    (
        "/api/v1/adjustments/{adjustment_id}/lines/{line_id}",
        "PATCH",
    ),
    ("/api/v1/auth/staff-tab", "POST"),
    ("/api/v1/bank-rules/{rule_id}", "PATCH"),
    ("/api/v1/customers/{customer_id}/portal-invitations", "POST"),
    ("/api/v1/picks", "POST"),
    ("/api/v1/portal/orders", "POST"),
    ("/api/v1/purchase-orders/{po_id}", "PATCH"),
    ("/api/v1/roles/{role_id}", "PATCH"),
    ("/api/v1/sales-staff/{staff_id}", "PATCH"),
    ("/api/v1/settings/logo", "POST"),
    ("/api/v1/skus/{sku_id}/photo", "POST"),
    ("/api/v1/storefront/orders/{handoff_id}/refunds", "POST"),
    ("/api/v1/till/held-sales/delete", "PATCH"),
];

#[actix_web::test]
async fn every_path_tells_a_wrong_method_its_first_route() {
    let app = TestApp::new().await;
    let client = app.anonymous();
    let document = client.get("/openapi.json").await.expect(200);
    for (path, item) in document["paths"].as_object().unwrap() {
        let known = NOT_GET_FIRST.iter().find(|(other, _)| other == path);
        let wanted = match known {
            Some((_, method)) => (*method).to_owned(),
            None if item.get("get").is_some() => "GET".to_owned(),
            None => {
                let methods: Vec<&String> = item.as_object().unwrap().keys().collect();
                assert_eq!(methods.len(), 1, "{path}: which one is first?");
                methods[0].to_uppercase()
            }
        };
        let segments = path.split('/').map(|segment| match segment {
            parameter if parameter.starts_with('{') => "11111111-1111-1111-1111-111111111111",
            fixed => fixed,
        });
        let address = segments.collect::<Vec<_>>().join("/");
        let wrong = client.request(Method::TRACE, &address).send().await;
        let answer = (wrong.status(), wrong.header("allow"));
        assert_eq!(answer, (405, Some(wanted.as_str())), "{path}");
    }
}

#[actix_web::test]
async fn cors_answers_like_starlette() {
    let app = TestApp::new().await;
    let known = "http://localhost:3003";
    let preflight = |origin: &str, method: &str| {
        app.anonymous()
            .request(Method::OPTIONS, LOCATIONS)
            .header("origin", origin)
            .header("access-control-request-method", method)
            .header("access-control-request-headers", "x-firstout-tab")
            .send()
    };
    let allowed = preflight(known, "PATCH").await;
    assert_eq!((allowed.status(), allowed.text().as_str()), (200, "OK"));
    assert_eq!(allowed.header("access-control-allow-origin"), Some(known));
    assert_eq!(
        allowed.header("access-control-allow-headers"),
        Some("x-firstout-tab")
    );
    assert_eq!(
        allowed.header("access-control-allow-credentials"),
        Some("true")
    );
    assert_eq!(allowed.header("access-control-max-age"), Some("600"));
    assert_eq!(
        allowed.header("access-control-allow-methods"),
        Some("DELETE, GET, HEAD, OPTIONS, PATCH, POST, PUT")
    );
    let refused = preflight("https://evil.example", "PATCH").await;
    assert_eq!(
        (refused.status(), refused.text().as_str()),
        (400, "Disallowed CORS origin")
    );
    assert_eq!(refused.header("access-control-allow-origin"), None);

    let simple = app
        .anonymous()
        .with_header("origin", known)
        .get("/api/v1/health")
        .await;
    assert_eq!(simple.header("access-control-allow-origin"), Some(known));
    assert_eq!(simple.header("vary"), Some("Origin"));
    // A refusal carries the headers too, or the browser hides it from the frontend.
    let unauthorised = app
        .anonymous()
        .with_header("origin", known)
        .get(LOCATIONS)
        .await;
    assert_eq!(
        (
            unauthorised.status(),
            unauthorised.header("access-control-allow-origin")
        ),
        (401, Some(known))
    );
}

#[actix_web::test]
async fn an_unexpected_error_shows_nothing_and_rolls_back() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let before = owner.get(LOCATIONS).await.expect(200);
    app.sql("ALTER TABLE location_bins RENAME COLUMN code TO gone", &[]);
    let response = owner
        .post(
            LOCATIONS,
            json!({"name": "Half saved", "type": "warehouse"}),
        )
        .await;
    assert_eq!(
        (response.status(), response.text().as_str()),
        (500, "Internal Server Error")
    );
    assert_eq!(owner.get(LOCATIONS).await.expect(200), before);
}

/// Money keeps the scale of its column, and instants keep microseconds.
#[actix_web::test]
async fn stored_values_print_as_python_prints_them() {
    #[derive(diesel::QueryableByName)]
    struct Stored {
        #[diesel(sql_type = Numeric)]
        price: Decimal,
        #[diesel(sql_type = Numeric)]
        nothing: Decimal,
        #[diesel(sql_type = Numeric)]
        stock: Quantity,
        #[diesel(sql_type = diesel::sql_types::Timestamp)]
        at: Timestamp,
        #[diesel(sql_type = Timestamptz)]
        zoned: UtcTimestamp,
    }
    let app = TestApp::new().await;
    let stored: Stored = sql_query(
        "SELECT 1250::numeric(14,2) AS price, 0::numeric(14,2) AS nothing, 2.5::numeric(14,4) AS stock,
                timestamp '2026-01-02 03:04:05.12' AS at, timestamptz '2026-01-02 05:04:05+02' AS zoned",
    )
    .get_result(&mut app.app_connection())
    .unwrap();
    assert_eq!(
        json!([
            stored.price,
            stored.nothing,
            stored.stock,
            stored.at,
            stored.zoned
        ]),
        json!([
            "1250.00",
            "0.00",
            2.5,
            "2026-01-02T03:04:05.120000",
            "2026-01-02T03:04:05Z"
        ])
    );
}
