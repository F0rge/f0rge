//! Clerk-approved trade customer drafts remain subject to staff confirmation.

use serde_json::{Value, json};

use crate::support::{
    TestApp,
    factories::{
        customers::customer,
        portal::{invitation_token, personal_client, verified_person},
        skus::opening_sku,
        stock::on_hand,
    },
};

#[actix_web::test]
async fn test_trade_portal_draft_order_staff_confirm_holds() {
    let app = TestApp::new().await;
    verified_person(&app, "user_trade_designer", "designer@studio.example");
    let owner = app.owner().await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    let sofa = opening_sku(
        &owner,
        "PORTAL-SOFA",
        &location_id,
        2,
        "100.00",
        Some("1000.00"),
    )
    .await;
    let sku_id = sofa["id"].as_str().unwrap();
    let customer_id = customer("Trade Studio")
        .with("customer_type", "trade")
        .with("email", "studio@example.com")
        .create_id(&owner)
        .await;
    let invited = owner
        .post(
            &format!("/api/v1/customers/{customer_id}/portal-invitations"),
            json!({"email": "designer@studio.example"}),
        )
        .await
        .expect(201);
    // Checks that the link has no query and that its fragment is `token=...`.
    let token = invitation_token(&invited);

    let people = || {
        app.value(
            "SELECT jsonb_build_array((SELECT count(*) FROM users), (SELECT count(*) FROM memberships)) AS value",
            &[],
        )
    };
    let before = people();
    let personal = personal_client(&app, "user_trade_designer");
    let accepted = personal
        .post("/api/v1/portal/invitations/accept", json!({"token": token}))
        .await;
    let access = accepted.expect(201);
    assert_eq!(accepted.header("set-cookie"), None);
    assert_eq!(access["customer_id"], customer_id.as_str());
    assert_eq!(people(), before);

    let portal = personal.with_header("X-Firstout-Portal-Access", access["id"].as_str().unwrap());
    let nobody = app.anonymous();
    assert_eq!(nobody.get("/api/v1/quotes").await.status(), 401);
    assert_eq!(portal.get("/api/v1/quotes").await.status(), 401);
    let me = portal.get("/api/v1/portal/me").await.expect(200);
    assert_eq!(me["customer_id"], customer_id.as_str());
    let catalogue = portal.get("/api/v1/portal/catalogue").await.expect(200);
    assert!(
        catalogue
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == sku_id)
    );
    let draft = portal
        .post(
            "/api/v1/portal/orders",
            json!({"lines": [{"sku_id": sku_id, "qty": 1}]}),
        )
        .await
        .expect(201);
    assert_eq!(draft["status"], "draft");
    assert_eq!(draft["hold_stock"], Value::Bool(false));
    assert!(draft["so_number"].as_str().unwrap().starts_with("SO-"));

    let listed = owner.get("/api/v1/orders").await.expect(200);
    assert!(
        listed["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == draft["id"] && item["status"] == "draft")
    );
    let on_hand_before = on_hand(&owner, sku_id, &location_id).await;
    let confirmed = owner
        .post(
            &format!("/api/v1/orders/{}/confirm", draft["id"].as_str().unwrap()),
            json!({"location_id": location_id, "hold_stock": true}),
        )
        .await
        .expect(200);
    assert_eq!(confirmed["status"], "open");
    assert_eq!(confirmed["hold_stock"], Value::Bool(true));
    assert_eq!(
        on_hand(&owner, sku_id, &location_id).await,
        on_hand_before - 1.0
    );

    let another = portal
        .post(
            "/api/v1/portal/orders",
            json!({"lines": [{"sku_id": sku_id, "qty": 1}]}),
        )
        .await
        .expect(201);
    let path = format!("/api/v1/orders/{}", another["id"].as_str().unwrap());
    let confirmed = owner
        .post(
            &format!("{path}/confirm"),
            json!({"deposit": {"amount":"200", "tender":"eft"}}),
        )
        .await
        .expect(200);
    assert_eq!(confirmed["status"], "open");
    assert_eq!(confirmed["amount_paid"], "200.00");
    assert_eq!(confirmed["payments"], json!([]));
    let saved = owner.get(&path).await.expect(200);
    assert_eq!(saved["balance"], confirmed["balance"]);
    assert_eq!(saved["payments"].as_array().unwrap().len(), 1);
    assert_eq!(saved["payments"][0]["amount"], "200.00");
}

#[actix_web::test]
async fn historical_private_price_notes_stay_off_portal_orders_and_quote_pdfs() {
    use crate::support::{
        factories::{portal::portal_client, price_lists::price_list, skus::priced_sku},
        pdf,
    };

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sku = priced_sku(&owner, "SAFE-STOCK-REF", "1000.00").await;
    let list = price_list(
        &owner,
        "Agreements for sample. SYNTHETIC-PRIVATE-PRICE-LIST",
        &[],
    )
    .await;
    let customer = customer("Portal Warning Fixture")
        .with("price_classification", "Wholesale")
        .with("price_list_id", list)
        .create_id(&owner)
        .await;
    let portal = portal_client(
        &app,
        &owner,
        &customer,
        "synthetic_warning_buyer",
        "warning@example.com",
    )
    .await;
    let payload = json!({"lines": [{"sku_id":sku["id"],"qty":1}]});
    let draft = portal
        .post("/api/v1/portal/orders", payload.clone())
        .await
        .expect(201);
    let draft_id = draft["id"].as_str().unwrap();
    let staff = owner
        .get(&format!("/api/v1/orders/{draft_id}"))
        .await
        .expect(200);
    assert!(
        staff["lines"][0]["price_warning"]
            .as_str()
            .unwrap()
            .contains("SYNTHETIC-PRIVATE-PRICE-LIST")
    );

    let historical = "  No price in Agreements for sample. SYNTHETIC-PRIVATE-PRICE-LIST for SAFE-STOCK-REF. Wholesale price is missing for SAFE-STOCK-REF; using Retail price";
    app.sql(
        "UPDATE sales_order_lines SET price_warning=$2 WHERE sales_order_id=$1::uuid",
        &[draft_id, historical],
    );
    let listed = portal.get("/api/v1/portal/orders").await.expect(200);
    assert_eq!(listed[0]["id"], draft_id);

    let mut quote_body = payload;
    quote_body["customer_id"] = json!(customer);
    let quote = owner.post("/api/v1/quotes", quote_body).await.expect(201);
    let quote_id = quote["id"].as_str().unwrap();
    app.sql(
        "UPDATE quote_lines SET price_warning=$2 WHERE quote_id=$1::uuid",
        &[quote_id, historical],
    );
    let template = owner
        .get("/api/v1/settings/document-template")
        .await
        .expect(200);
    let printed = owner.get(&format!("/api/v1/quotes/{quote_id}/pdf")).await;
    let preview = owner
        .post(
            "/api/v1/settings/document-template/preview",
            json!({
                "kind":"quote", "sample_id":quote_id, "template":template["template"]
            }),
        )
        .await;
    let safe = "Wholesale price is missing for SAFE-STOCK-REF; using Retail price";
    for document in [printed, preview] {
        assert_eq!(document.status(), 200);
        let text = pdf::text(document.bytes());
        assert!(!text.contains("SYNTHETIC-PRIVATE-PRICE-LIST"));
        assert!(
            text.split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .contains(safe)
        );
    }

    for order in [draft, listed[0].clone()] {
        assert_eq!(order["lines"][0]["price_warning"], safe);
        assert!(order["lines"][0]["suspect_price_warning"].is_null());
    }
}

#[actix_web::test]
async fn overlapping_historical_warnings_require_the_actual_public_sku_reference() {
    use crate::support::{
        factories::{portal::portal_client, skus::priced_sku},
        pdf,
    };

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let short = "A-1; using Retail price";
    let legitimate = "SYNTHETIC-OVERLAP for A-1";
    let dotted = "B.5. Decorator price is missing for B";
    let skus = [
        priced_sku(&owner, short, "1000.00").await,
        priced_sku(&owner, legitimate, "1000.00").await,
        priced_sku(&owner, dotted, "1000.00").await,
    ];
    let customer = customer("Historical Price Fixture")
        .with("price_classification", "Wholesale")
        .create_id(&owner)
        .await;
    let portal = portal_client(
        &app,
        &owner,
        &customer,
        "synthetic_overlap_buyer",
        "overlap@example.com",
    )
    .await;
    let lines: Vec<_> = skus
        .iter()
        .map(|sku| json!({"sku_id":sku["id"], "qty":1}))
        .collect();
    let draft = portal
        .post("/api/v1/portal/orders", json!({"lines":lines}))
        .await
        .expect(201);
    let quotation = owner
        .post(
            "/api/v1/quotes",
            json!({"customer_id":customer,"lines":lines}),
        )
        .await
        .expect(201);
    let draft_id = draft["id"].as_str().unwrap();
    let quote_id = quotation["id"].as_str().unwrap();

    let overlapping = "No price in Rates for SYNTHETIC-OVERLAP for A-1. Wholesale price is missing for SYNTHETIC-OVERLAP for A-1; using Retail price";
    let ambiguous_public =
        format!("Wholesale price is missing for {legitimate}; using Retail price");
    let dotted_public = format!("Wholesale price is missing for {dotted}; using Retail price");
    let dotted_staff = format!("No price in SYNTHETIC-PRIVATE for {dotted}. {dotted_public}");
    for (sku, warning) in skus.iter().zip([overlapping, overlapping, &dotted_staff]) {
        let sku_id = sku["id"].as_str().unwrap();
        app.sql("UPDATE sales_order_lines SET price_warning=$3 WHERE sales_order_id=$1::uuid AND sku_id=$2::uuid",
            &[draft_id, sku_id, warning]);
        app.sql(
            "UPDATE quote_lines SET price_warning=$3 WHERE quote_id=$1::uuid AND sku_id=$2::uuid",
            &[quote_id, sku_id, warning],
        );
    }

    let staff = owner
        .get(&format!("/api/v1/orders/{draft_id}"))
        .await
        .expect(200);
    let orders = portal.get("/api/v1/portal/orders").await.expect(200);
    for ((sku, warning), expected) in skus
        .iter()
        .zip([overlapping, overlapping, &dotted_staff])
        .zip([
            None,
            Some(ambiguous_public.as_str()),
            Some(dotted_public.as_str()),
        ])
    {
        let for_sku = |rows: &Value| {
            rows.as_array()
                .unwrap()
                .iter()
                .find(|line| line["sku_id"] == sku["id"])
                .unwrap()["price_warning"]
                .clone()
        };
        assert_eq!(for_sku(&staff["lines"]), warning);
        assert_eq!(for_sku(&orders[0]["lines"]), json!(expected));
    }

    let printed = owner.get(&format!("/api/v1/quotes/{quote_id}/pdf")).await;
    assert_eq!(printed.status(), 200);
    let text = pdf::text(printed.bytes())
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert_eq!(text.matches(ambiguous_public.as_str()).count(), 1);
    assert!(text.contains(&dotted_public));
    assert!(!text.contains("SYNTHETIC-PRIVATE"));
}
