//! Authenticated media bytes remain usable with fresh Clerk bearer tokens.

use firstout_backend::application::ports::Storage;
use serde_json::json;

use crate::support::{
    OWNER_EMAIL, TestApp,
    factories::{ledger::id_of, rows::insert, skus::sku},
};

const IMAGE: &[u8] = include_bytes!("fixtures/logo.jpg");

/// The app reads through the storage port, whose fake holds the file. The bucket settings are
/// on, so an answer that redirects to the bucket instead would show.
#[actix_web::test]
async fn test_remote_media_returns_authenticated_bytes_without_redirect() {
    for asset in ["sku", "logo"] {
        let app = TestApp::with_config(|config| {
            config.bucket_name = "synthetic-media-bucket".into();
            config.aws_access_key_id = "synthetic-only-id".into();
            config.aws_secret_access_key = "synthetic-only-secret".into();
            config.aws_endpoint_url_s3 = "https://storage.synthetic.invalid".into();
        })
        .await;
        let storage = &app.fakes().storage;
        storage.presign_with("https://storage.synthetic.invalid");
        let name = format!("synthetic/{asset}.jpg");
        let key = storage.save(app.team_id(), &name, IMAGE).unwrap();
        assert!(key.contains(&format!("tenants/{}/{name}", app.team_id())));
        let endpoint = if asset == "sku" {
            let created = sku("MEDIA-REMOTE")
                .with("our_barcode", "MEDIA-REMOTE")
                .with("name", "Synthetic media SKU")
                .with("design", "Synthetic media design")
                .with("fabric", "Synthetic media fabric")
                .create(&app.owner().await)
                .await;
            let set = "UPDATE skus SET photo_storage_key = $2 WHERE id = $1::uuid";
            assert_eq!(app.sql(set, &[id_of(&created), &key]), 1);
            format!("/api/v1/skus/{}/photo", id_of(&created))
        } else {
            let team = app.team_id().to_string();
            app.sql(
                "DELETE FROM team_settings WHERE team_id = $1::uuid",
                &[&team],
            );
            insert(
                &app,
                "team_settings",
                json!({"team_id": team, "vat_rate": 0.15, "home_currency": "ZAR", "logo_storage_key": key}),
            );
            "/api/v1/settings/logo".to_owned()
        };

        let before = storage.calls().len();
        let calls = || storage.calls().split_off(before);
        let response = app.client_for(OWNER_EMAIL).get(&endpoint).await;
        assert_eq!(response.status(), 200, "{asset}: {}", response.text());
        assert_eq!(response.bytes(), IMAGE);
        let content_type = response.header("content-type").unwrap();
        assert!(content_type.starts_with("image/jpeg"), "{content_type}");
        assert_eq!(response.header("location"), None);
        assert_eq!(calls(), [format!("read {key}")]);
        app.anonymous().get(&endpoint).await.expect(401);
        assert_eq!(calls(), [format!("read {key}")]);
    }
}
