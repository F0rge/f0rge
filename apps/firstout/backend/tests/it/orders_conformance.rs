//! Conformance checks for the orders routes with the coordinated HTTP and billing changes.

use actix_web::http::Method;
use diesel::connection::SimpleConnection;
use serde_json::{Value, json};

use crate::{
    sales_orders::open_held_order,
    support::{
        TestApp,
        factories::{
            accounts::balance,
            customers::customer,
            portal::portal_client,
            price_lists::price_list,
            skus::priced_sku,
            values::{dec, decimal, text},
        },
        pdf,
    },
};

#[actix_web::test]
async fn renamed_sku_warnings_in_portal_and_quote_documents_use_current_public_references() {
    let _: fn(&str, Option<&str>) -> Option<String> =
        firstout_backend::domain::pricing::customer_price_warning;
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let confidential = "FX2 Staff Rate Card";
    let list = price_list(&owner, confidential, &[]).await;
    let customer = customer("Estúdio de Café")
        .with("price_classification", "Wholesale")
        .with("price_list_id", list)
        .create_id(&owner)
        .await;
    let portal = portal_client(
        &app,
        &owner,
        &customer,
        "synthetic_rename_buyer",
        "rename@example.com",
    )
    .await;
    let plain = "RENAME-PLAIN-OLD";
    let nested = "OLD. Decorator price is missing for NEW";
    let stable = "STABLE.DOT";
    let mut ids = Vec::new();
    for reference in [plain, nested, stable] {
        let sku = priced_sku(&owner, reference, "1000.00").await;
        ids.push(text(&sku["id"]).to_owned());
    }
    let plain_safe = format!("Wholesale price is missing for {plain}; using Retail price");
    let nested_safe = format!("Wholesale price is missing for {nested}; using Retail price");
    let stable_safe = format!("Wholesale price is missing for {stable}; using Retail price");
    // The pinned Python warning parser strips the first complete staff clause.
    // These are synthetic inputs. Preserve the observed oracle while tightening Rust output.
    let python = std::env::var("FO_BRIDGE").is_ok();
    let legacy_nested = format!("Decorator price is missing for NEW. {nested_safe}");
    let before_nested = if python { &legacy_nested } else { &nested_safe };
    let lines: Vec<_> = ids
        .iter()
        .map(|sku| json!({"sku_id":sku, "qty":1}))
        .collect();
    let order = portal
        .post("/api/v1/portal/orders", json!({"lines":lines}))
        .await
        .expect(201);
    let order_id = text(&order["id"]);
    let quote = owner
        .post(
            "/api/v1/quotes",
            json!({"customer_id":customer,"lines":lines}),
        )
        .await
        .expect(201);
    let quote_path = format!("/api/v1/quotes/{}", text(&quote["id"]));

    let by_sku = |document: &Value, index: usize| {
        document["lines"]
            .as_array()
            .unwrap()
            .iter()
            .find(|line| line["sku_id"] == ids[index])
            .unwrap_or_else(|| panic!("missing line for SKU {}", ids[index]))
            .clone()
    };
    for (index, warning) in [&plain_safe, before_nested, &stable_safe]
        .into_iter()
        .enumerate()
    {
        let line = by_sku(&order, index);
        assert_eq!(line["price_warning"], warning.as_str());
        assert!(line["suspect_price_warning"].is_null());
    }

    for (sku, name) in ids.iter().zip(["RENAME-PLAIN-NEW", "NEW"]) {
        let renamed = owner
            .patch(&format!("/api/v1/skus/{sku}"), json!({"our_ref":name}))
            .await
            .expect(200);
        assert_eq!(renamed["our_ref"], name);
    }
    let history = portal.get("/api/v1/portal/orders").await.expect(200);
    let saved = history
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == order_id)
        .unwrap();
    let staff_order = owner
        .get(&format!("/api/v1/orders/{order_id}"))
        .await
        .expect(200);
    let staff_quote = owner.get(&quote_path).await.expect(200);
    for (index, (original, current, original_warning)) in [
        (plain, "RENAME-PLAIN-NEW", &plain_safe),
        (nested, "NEW", &nested_safe),
        (stable, stable, &stable_safe),
    ]
    .into_iter()
    .enumerate()
    {
        let stored = format!("No price in {confidential} for {original}. {original_warning}");
        for document in [&staff_order, &staff_quote] {
            let line = by_sku(document, index);
            assert_eq!(line["price_warning"], stored);
            assert_eq!(line["our_ref"], current);
        }
        let line = by_sku(saved, index);
        assert_eq!(line["our_ref"], current);
        let expected = match index {
            0 if python => json!(plain_safe),
            1 if python => json!(legacy_nested),
            2 => json!(stable_safe),
            _ => Value::Null,
        };
        assert_eq!(line["price_warning"], expected);
        assert!(line["suspect_price_warning"].is_null());
    }
    let current = portal
        .post("/api/v1/portal/orders", json!({"lines":lines}))
        .await
        .expect(201);
    for (index, reference) in ["RENAME-PLAIN-NEW", "NEW", stable].into_iter().enumerate() {
        let line = by_sku(&current, index);
        assert_eq!(
            line["price_warning"],
            format!("Wholesale price is missing for {reference}; using Retail price")
        );
        assert!(line["suspect_price_warning"].is_null());
    }

    let template = owner
        .get("/api/v1/settings/document-template")
        .await
        .expect(200);
    let download = owner.get(&format!("{quote_path}/pdf")).await;
    let preview = owner
        .post(
            "/api/v1/settings/document-template/preview",
            json!({"kind":"quote", "sample_id":quote["id"], "template":template["template"]}),
        )
        .await;
    for document in [download, preview] {
        assert_eq!(document.status(), 200);
        assert_eq!(document.header("content-type"), Some("application/pdf"));
        assert_eq!(document.header("content-disposition"), None);
        let rendered = pdf::text(document.bytes())
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        assert!(rendered.contains("Estúdio de Café"), "{rendered}");
        assert!(rendered.contains(&stable_safe), "{rendered}");
        assert!(!rendered.contains(confidential), "{rendered}");
        if python {
            assert!(rendered.contains(&plain_safe), "{rendered}");
            assert!(rendered.contains(&legacy_nested), "{rendered}");
        } else {
            assert!(!rendered.contains(&plain_safe), "{rendered}");
            assert!(!rendered.contains(&nested_safe), "{rendered}");
            assert!(
                !rendered.contains("Decorator price is missing for NEW; using Retail price"),
                "{rendered}"
            );
        }
    }
}

#[actix_web::test]
async fn quote_and_portal_request_media_and_unicode_errors_match_fastapi() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sku = priced_sku(&owner, "MEDIA-TEST", "1000").await;
    let customer = customer("Media fixture")
        .with("price_classification", "Wholesale")
        .create_id(&owner)
        .await;
    let portal = portal_client(
        &app,
        &owner,
        &customer,
        "synthetic_media_buyer",
        "media@example.com",
    )
    .await;
    let lines = json!([{"sku_id":sku["id"],"qty":1}]);
    for (client, path, body) in [
        (
            &owner,
            "/api/v1/quotes",
            json!({"customer_id":customer,"lines":lines}),
        ),
        (&portal, "/api/v1/portal/orders", json!({"lines":lines})),
    ] {
        let body = body.to_string();
        let explicit_empty = client.clone().with_header("Content-Type", "");
        for no_media in [client, &explicit_empty] {
            let invalid = no_media
                .request(Method::POST, path)
                .bytes("", body.clone())
                .send()
                .await;
            assert_eq!(
                invalid.expect(422),
                json!({"detail":[{
                    "type":"model_attributes_type", "loc":["body"],
                    "msg":"Input should be a valid dictionary or object to extract fields from",
                    "input":body,
                }]}),
                "{path}"
            );
        }
        let invalid = client
            .request(Method::POST, path)
            .bytes("application/json", r#"{"notes":"é😀",}"#)
            .send()
            .await;
        assert_eq!(
            invalid.expect(422),
            json!({"detail":[{
                "type":"json_invalid", "loc":["body",14], "msg":"JSON decode error", "input":{},
                "ctx":{"error":"Expecting property name enclosed in double quotes"},
            }]}),
            "{path}"
        );
        let created = client
            .request(Method::POST, path)
            .bytes("application/vnd.firstout+json; charset=UTF-8", body)
            .send()
            .await
            .expect(201);
        assert_eq!(created["lines"][0]["sku_id"], sku["id"]);
    }
}

#[actix_web::test]
async fn committed_order_payment_uses_classified_private_response_failure_logs() {
    use std::{
        io,
        sync::{Arc, Mutex},
    };

    #[derive(Clone)]
    struct Capture(Arc<Mutex<Vec<u8>>>);
    impl io::Write for Capture {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(data);
            Ok(data.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let held = open_held_order(&app, &owner, "FX2-PRIVATE-ORDER-SKU", None).await;
    let id = text(&held.order["id"]);
    let path = format!("/api/v1/orders/{id}");
    let deposits = balance(&owner, "2300").await;
    app.admin()
        .batch_execute(
            "CREATE TABLE fx2_after_order_update (ready boolean NOT NULL);
         CREATE FUNCTION fx2_arm_response_failure() RETURNS trigger LANGUAGE plpgsql
             SECURITY DEFINER SET search_path = pg_catalog, public AS $$
         BEGIN INSERT INTO fx2_after_order_update VALUES (true); RETURN NEW; END $$;
         CREATE TRIGGER fx2_arm_response_failure AFTER UPDATE OF amount_paid ON sales_orders
             FOR EACH ROW EXECUTE FUNCTION fx2_arm_response_failure();
         CREATE FUNCTION fx2_private_order_read() RETURNS boolean LANGUAGE plpgsql
             SECURITY DEFINER SET search_path = pg_catalog, public AS $$
         BEGIN
             IF EXISTS (SELECT FROM fx2_after_order_update WHERE ready) THEN
                 RAISE EXCEPTION USING ERRCODE = '40001', MESSAGE = 'fx2-private-error-message',
                     DETAIL = 'fx2-private-error-detail', HINT = 'fx2-private-error-hint';
             END IF;
             RETURN true;
         END $$;
         CREATE POLICY fx2_private_order_read ON sales_order_payments AS RESTRICTIVE
             FOR SELECT TO fo_test_app USING (fx2_private_order_read());",
        )
        .unwrap();
    let log = Arc::new(Mutex::new(Vec::new()));
    let capture = Capture(log.clone());
    let subscriber = tracing_subscriber::fmt()
        .without_time()
        .with_ansi(false)
        .with_writer(move || capture.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    let response = owner
        .post(
            &format!("{path}/payments"),
            json!({"amount":"425.42","tender":"eft","notes":"fx2-private-body-value"}),
        )
        .await;
    assert_eq!(response.status(), 500);
    assert_eq!(response.text(), "Internal Server Error");
    let recorded = String::from_utf8(log.lock().unwrap().clone()).unwrap();
    assert!(
        recorded.contains("database_serialization_failure"),
        "{recorded}"
    );
    for private in [
        "fx2-private",
        "FX2-PRIVATE-ORDER-SKU",
        "425.42",
        "sales_order_payments",
    ] {
        assert!(!recorded.contains(private), "{recorded}");
    }
    app.sql("UPDATE fx2_after_order_update SET ready=false", &[]);
    let durable = owner.get(&path).await.expect(200);
    assert_eq!(decimal(&durable["amount_paid"]), dec("425.42"));
    assert_eq!(durable["payments"].as_array().unwrap().len(), 1);
    assert_eq!(balance(&owner, "2300").await - deposits, dec("-425.42"));
}

#[test]
fn combined_order_openapi_preserves_the_scoped_validation_contract() {
    let contract = serde_json::to_value(firstout_backend::app::openapi()).unwrap();
    let legacy: Value = serde_json::from_str(include_str!("../../openapi.json")).unwrap();
    let paths = legacy["paths"].as_object().unwrap();
    let mut scoped = 0;
    let mut validated = 0;
    for (path, operations) in paths {
        let specific_order_path = ["/quotes", "/orders", "/laybys", "/portal"]
            .iter()
            .map(|prefix| format!("/api/v1{prefix}"))
            .any(|prefix| {
                path == &prefix
                    || path
                        .strip_prefix(&prefix)
                        .is_some_and(|tail| tail.starts_with('/'))
            });
        if !specific_order_path && path != "/api/v1/settings/document-template/preview" {
            continue;
        }
        for (method, expected) in operations.as_object().unwrap() {
            if !["get", "post", "put", "patch", "delete"].contains(&method.as_str()) {
                continue;
            }
            scoped += 1;
            let actual = &contract["paths"][path][method];
            assert!(actual.is_object(), "{method} {path}");
            assert!(
                actual.get("x-firstout-no-validation").is_none(),
                "{method} {path}"
            );
            if path == "/api/v1/portal/logout" {
                assert_eq!(
                    actual["responses"]
                        .as_object()
                        .unwrap()
                        .keys()
                        .collect::<Vec<_>>(),
                    ["204"],
                );
            } else {
                validated += 1;
                let intended =
                    &expected["responses"]["422"]["content"]["application/json"]["schema"]["$ref"];
                assert_eq!(
                    intended, "#/components/schemas/HTTPValidationError",
                    "{method} {path}"
                );
                let response = &actual["responses"]["422"];
                assert_eq!(
                    response["description"], "Validation Error",
                    "{method} {path}"
                );
                assert_eq!(
                    response["content"]["application/json"]["schema"]["$ref"], *intended,
                    "{method} {path}"
                );
            }
            let statuses = |operation: &Value| {
                operation["responses"]
                    .as_object()
                    .unwrap()
                    .keys()
                    .cloned()
                    .collect::<Vec<_>>()
            };
            assert_eq!(statuses(actual), statuses(expected), "{method} {path}");
        }
    }
    assert_eq!((scoped, validated), (34, 33));
    let portal_object = |path: &str, method: &str, status: &str| {
        &contract["paths"][path][method]["responses"][status]["content"]["application/json"]["schema"]
    };
    for schema in [
        &portal_object("/api/v1/portal/organisations", "get", "200")["items"],
        portal_object("/api/v1/portal/invitations/accept", "post", "201"),
    ] {
        assert_eq!(schema["type"], "object");
        assert!(schema.get("additionalProperties").is_some(), "{schema}");
    }
    let schemas = &contract["components"]["schemas"];
    assert!(schemas.get("StorefrontHandoffStatus").is_none());
    assert_eq!(
        schemas["HTTPValidationError"]["properties"]["detail"]["items"]["$ref"],
        "#/components/schemas/ValidationError",
    );
    let validation = &schemas["ValidationError"];
    for field in ["loc", "msg", "type"] {
        assert!(
            validation["required"]
                .as_array()
                .unwrap()
                .contains(&json!(field))
        );
    }
    assert_eq!(validation["properties"]["loc"]["type"], "array");
    assert_eq!(
        validation["properties"]["loc"]["items"]["anyOf"],
        json!([{"type":"string"}, {"type":"integer"}])
    );
    for model in [
        "QuoteLineCreate",
        "LaybyLineCreate",
        "PortalOrderLineCreate",
    ] {
        let quantity = &schemas[model]["properties"]["qty"];
        assert_eq!(quantity["type"], "integer", "{model}");
        assert_eq!(quantity["exclusiveMinimum"], 0, "{model}");
    }
}
