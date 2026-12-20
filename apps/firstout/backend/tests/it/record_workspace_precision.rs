//! A signed SKU review must keep the same precision when the server language changes.

use actix_web::HttpServer;
use firstout_backend::app;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, OWNER_EMAIL, TestApp,
    factories::{
        roles::create_role,
        rows::insert,
        skus::{id, sku},
    },
};

const PREFIX: &str = "/api/v1/record-workspaces/skus";

struct Native {
    client: reqwest::Client,
    base: String,
}

impl Native {
    async fn post(&self, token: &str, step: &str, body: Value) -> Value {
        let response = self
            .client
            .post(format!("{}{PREFIX}/{step}", self.base))
            .header(reqwest::header::HOST, "test")
            .bearer_auth(token)
            .json(&body)
            .send()
            .await
            .unwrap();
        let status = response.status();
        let value: Value = response.json().await.unwrap();
        assert_eq!(status, 200, "{step}: {value}");
        value
    }
}

struct Exchange<'a> {
    native: &'a Native,
    bridge_client: &'a Client,
    token: &'a str,
    sku: &'a str,
}

impl Exchange<'_> {
    async fn post(&self, native: bool, step: &str, body: Value) -> Value {
        if native {
            self.native.post(self.token, step, body).await
        } else {
            self.bridge_client
                .post(&format!("{PREFIX}/{step}"), body)
                .await
                .expect(200)
        }
    }

    async fn query(&self, native: bool) -> Value {
        let page = self
            .post(
                native,
                "query",
                json!({"q": "TINY-WORKSPACE", "lifecycle": "all"}),
            )
            .await;
        assert_eq!(page["selection_ids"], json!([self.sku]));
        page
    }

    async fn review(&self, native: bool, body: Value) -> Value {
        let preview = self.post(native, "preflight", body).await;
        assert_eq!(preview["eligible_count"], 1, "{}", preview["blocked"]);
        assert_eq!(preview["blocked_count"], 0, "{}", preview["blocked"]);
        preview
    }

    async fn apply_and_replay(&self, preview_from_native: bool, preview: Value) -> Value {
        let body =
            json!({"preflight_token": preview["preflight_token"], "request_id": Uuid::new_v4()});
        let outcome = self
            .post(!preview_from_native, "execute", body.clone())
            .await;
        assert_eq!(outcome["replayed"], false);
        let replay = self.post(preview_from_native, "execute", body).await;
        assert_eq!(replay["succeeded"], outcome["succeeded"]);
        assert_eq!(replay["failed"], outcome["failed"]);
        assert_eq!(replay["replayed"], true);
        outcome
    }
}

#[actix_web::test]
async fn workspace_small_cost_preserves_signed_reviews_in_both_directions() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let item = sku("TINY-WORKSPACE").create(&owner).await;
    let sku_id = id(&item);
    let mut cost_row = String::new();
    for (name, quantity, cost) in [("Kramerville", 1, "0.0100"), ("Bedfordview", 2, "0.0200")] {
        let location = app.location_id(&owner, name).await;
        cost_row = insert(
            &app,
            "location_stock",
            json!({
                "sku_id": sku_id, "location_id": location, "on_hand": quantity, "unit_cost_zar": cost,
            }),
        );
    }
    let role = create_role(&owner, "Catalogue without cost", &["catalogue.mutate"]).await;
    let warehouse = app
        .staff(
            "workspace-masked-cost@example.com",
            role["slug"].as_str().unwrap(),
        )
        .await;
    let owner_token = app.token_for(OWNER_EMAIL).sign();
    let warehouse_token = app.token_for("workspace-masked-cost@example.com").sign();
    let state = app.state().clone();
    let server = HttpServer::new(move || app::create(state.clone()))
        .workers(1)
        .bind(("127.0.0.1", 0))
        .unwrap();
    let native = Native {
        client: reqwest::Client::builder().no_proxy().build().unwrap(),
        base: format!("http://{}", server.addrs()[0]),
    };
    let server = server.run();
    let handle = server.handle();
    actix_web::rt::spawn(server);
    let owner = Exchange {
        native: &native,
        bridge_client: &owner,
        token: &owner_token,
        sku: sku_id,
    };
    let masked = Exchange {
        native: &native,
        bridge_client: &warehouse,
        token: &warehouse_token,
        sku: sku_id,
    };

    for (native_query, action) in [(true, "archive"), (false, "restore")] {
        let snapshot = owner.query(native_query).await;
        assert_eq!(
            snapshot["items"][0]["average_unit_cost_zar"],
            "0.01666666666666666666666666667"
        );
        let preview = owner
            .review(
                !native_query,
                json!({
                    "selection_token": snapshot["selection_token"], "action": action,
                }),
            )
            .await;
        let result = owner.apply_and_replay(!native_query, preview).await;
        assert_eq!(result["succeeded"], json!([sku_id]), "{result}");
    }
    for (native_preview, action) in [(true, "archive"), (false, "restore")] {
        let preview = owner
            .review(native_preview, json!({"ids": [sku_id], "action": action}))
            .await;
        let result = owner.apply_and_replay(native_preview, preview).await;
        assert_eq!(result["succeeded"], json!([sku_id]), "{result}");
    }

    let set_cost = |cost: &str| {
        app.sql(
            "UPDATE location_stock SET unit_cost_zar = $2::numeric WHERE id = $1::uuid",
            &[&cost_row, cost],
        );
    };
    let snapshot = owner.query(true).await;
    let before = owner
        .review(false, json!({"ids": [sku_id], "action": "archive"}))
        .await;
    set_cost("0.0300");
    let stale = owner
        .post(
            false,
            "preflight",
            json!({
                "selection_token": snapshot["selection_token"], "action": "archive",
            }),
        )
        .await;
    assert_eq!(
        stale["blocked"][0]["reason"],
        "Record changed since selection; refresh and review again"
    );
    let outcome = owner.apply_and_replay(false, before).await;
    assert_eq!(outcome["succeeded"], json!([]));
    assert_eq!(
        outcome["failed"][0]["reason"],
        "Record changed after review; refresh and review again"
    );

    let opaque = masked.query(false).await;
    assert_eq!(opaque["items"][0]["average_unit_cost_zar"], Value::Null);
    let masked_preview = masked
        .review(
            true,
            json!({
                "selection_token": opaque["selection_token"], "action": "archive",
            }),
        )
        .await;
    set_cost("0.0200");
    let opaque_again = masked.query(true).await;
    assert_eq!(
        opaque_again["items"][0]["average_unit_cost_zar"],
        Value::Null
    );
    assert_eq!(opaque_again["revisions"], opaque["revisions"]);
    let masked_done = masked.apply_and_replay(true, masked_preview).await;
    assert_eq!(masked_done["succeeded"], json!([sku_id]), "{masked_done}");
    handle.stop(false).await;
}
