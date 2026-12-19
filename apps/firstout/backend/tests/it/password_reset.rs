//! Retired local reset capabilities cannot alter credentials or send mail.

use serde_json::json;

use crate::support::{OWNER_EMAIL, TestApp};

#[actix_web::test]
async fn test_retired_reset_cannot_consume_old_capability_or_replace_password() {
    for valid_token in [false, true] {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let raw_token = "owned-retained-local-reset-capability";
        app.sql(
            "INSERT INTO password_reset_tokens (id, user_id, token_hash, expires_at, created_at)
             VALUES (gen_random_uuid(), $1::uuid, encode(sha256($2::bytea), 'hex'), now() + interval '1 hour', now())",
            &[&app.person(OWNER_EMAIL).to_string(), raw_token],
        );
        let credentials = || {
            app.rows(
                "SELECT password_hash, token_version FROM users WHERE email = $1",
                &[OWNER_EMAIL],
            )
        };
        let before = credentials();
        let response = owner
            .post(
                "/api/v1/auth/reset-password",
                json!({
                    "token": if valid_token { raw_token } else { "invalid-local-capability" },
                    "password": "must-not-replace-password",
                    "password_confirm": "must-not-replace-password",
                }),
            )
            .await;
        assert_eq!(response.status(), 400);
        assert!(response.detail().contains("Clerk"));
        assert_eq!(credentials(), before);
        assert!(
            app.value(
                "SELECT to_jsonb(used_at) AS value FROM password_reset_tokens",
                &[]
            )
            .is_null()
        );
    }
}
