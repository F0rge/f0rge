//! Clerk-approved trade customer drafts remain subject to staff confirmation.

use serde_json::{Value, json};

use crate::support::{
    TestApp,
    factories::{
        customers::customer,
        portal::{invitation_token, personal_client, verified_person},
        purchasing::receive,
        skus::set_retail_price,
        stock::on_hand,
    },
};

#[actix_web::test]
async fn test_trade_portal_draft_order_staff_confirm_holds() {
    let app = TestApp::new().await;
    verified_person(&app, "user_trade_designer", "designer@studio.example");
    let owner = app.owner().await;
    let sofa = receive(&app, &owner, "PORTAL-SOFA", 2, "Kramerville").await;
    let sku_id = sofa["id"].as_str().unwrap();
    set_retail_price(&owner, sku_id, "1000.00").await;
    let location_id = app.location_id(&owner, "Kramerville").await;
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
}
